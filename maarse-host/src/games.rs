//! Games between contacts: the rules are in `maarse_hostrules::games`. The
//! host keeps the web client's games (`POST /api/games`), one file per node
//! address in `<data>/games/`; the client sends the messages itself, over its
//! connection to the node. The Android app calls [`call`] and keeps its own.

use maarse_hostrules::games;
use rand_core::{OsRng, RngCore};
use std::path::Path;
use std::sync::Mutex;

/// Linked devices seen by the node: (device, person), lower-case hex. A person's
/// messages and game moves come from the person's address, even when a game was
/// offered to one of the devices.
static LINKS: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// The node tells that `device` is a linked device of `person`.
pub fn note_link(device: &str, person: &str) {
    let mut l = LINKS.lock().unwrap_or_else(|e| e.into_inner());
    if device != person && !l.iter().any(|(d, p)| d == device && p == person) {
        if l.len() >= 512 {
            l.remove(0);
        }
        l.push((device.to_string(), person.to_string()));
    }
}

/// The other addresses of the person `peer` belongs to (as device or as person).
fn same_person(peer: &str) -> Vec<String> {
    let peer = peer.to_ascii_lowercase();
    let l = LINKS.lock().unwrap_or_else(|e| e.into_inner());
    let mut out = Vec::new();
    for (d, p) in l.iter() {
        for (x, y) in [(d, p), (p, d)] {
            if *x == peer && !out.contains(y) {
                out.push(y.clone());
            }
        }
    }
    // Devices of the same person (siblings), through the person.
    let persons: Vec<String> = out.iter().chain(std::iter::once(&peer)).cloned().collect();
    for (d, p) in l.iter() {
        if persons.contains(p) && *d != peer && !out.contains(d) {
            out.push(d.clone());
        }
    }
    out
}

/// One request against saved games: (what to save if they changed, answer).
pub fn call(store: &str, request: &str) -> (Option<String>, String) {
    let mut request = request.to_string();
    if let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&request)
        && v["op"] == "receive"
        && let Some(peer) = v["peer"].as_str()
    {
        let same = same_person(peer);
        if !same.is_empty() {
            v["same"] = same.into();
            request = v.to_string();
        }
    }
    let h = games::handle(store, &request, &mut |b| OsRng.fill_bytes(b));
    (h.store, h.response)
}

fn error(status: &'static str, text: &str) -> (&'static str, String) {
    (status, serde_json::json!({ "ok": false, "error": text, "send": [] }).to_string())
}

/// Loads a word list for the word game (the Android app reads its files and calls this).
/// Returns the number of words used.
pub fn set_word_list(lang: &str, text: &str) -> Result<usize, &'static str> {
    games::set_word_list(lang, text)
}

/// The word lists that ship with Må:rse (third-party data with its own licences, see
/// `third-party/wordlists/LICENSES.md`): (language, gzip file).
const SHIPPED_LISTS: [(&str, &[u8]); 2] = [
    ("da", include_bytes!("../../third-party/wordlists/words/da.txt.gz")),
    ("en", include_bytes!("../../third-party/wordlists/words/en.txt.gz")),
];

/// The text of a gzip file made by `gzip -n` (one member, no extra fields).
fn gunzip(data: &[u8]) -> Option<String> {
    if data.len() < 18 || data[0] != 0x1f || data[1] != 0x8b || data[2] != 8 {
        return None;
    }
    let flags = data[3];
    let mut at = 10;
    if flags & 4 != 0 {
        at += 2 + usize::from(*data.get(at)?) + usize::from(*data.get(at + 1)?) * 256;
    }
    for bit in [8, 16] {
        if flags & bit != 0 {
            at += data.get(at..)?.iter().position(|&b| b == 0)? + 1;
        }
    }
    if flags & 2 != 0 {
        at += 2;
    }
    let raw = miniz_oxide::inflate::decompress_to_vec(data.get(at..data.len() - 8)?).ok()?;
    String::from_utf8(raw).ok()
}

/// Loads a gzipped word list (the Android app passes the file from its assets; it is
/// unpacked here, by the same code as the lists inside the host, so both give the same
/// list and fingerprint). Returns the number of words used.
pub fn set_word_list_gz(lang: &str, gz: &[u8]) -> Result<usize, &'static str> {
    games::set_word_list(lang, &gunzip(gz).ok_or("Not a gzip word list")?)
}

/// The shipped list of a language (`da`, `en`), unpacked.
pub fn shipped_word_list(lang: &str) -> Option<String> {
    gunzip(SHIPPED_LISTS.iter().find(|(l, _)| *l == lang)?.1)
}

/// Word lists for the word game: `<data>/words/<language>.txt` (`da.txt`,
/// `en.txt`), one word per line. Read again when a file changes. A language
/// without such a file uses the list that ships with the program; a file the
/// user places there wins.
fn load_word_lists(data_dir: &Path) {
    // (language, modified time of the user's file; None = the shipped list is loaded)
    static SEEN: Mutex<Vec<(String, Option<std::time::SystemTime>)>> = Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let mut own: Vec<String> = Vec::new();
    for e in std::fs::read_dir(data_dir.join("words")).into_iter().flatten().flatten() {
        let path = e.path();
        let (Some(lang), Some("txt")) = (path.file_stem().and_then(|s| s.to_str()), path.extension().and_then(|s| s.to_str())) else { continue };
        let Some(modified) = e.metadata().ok().and_then(|m| m.modified().ok()) else { continue };
        own.push(lang.to_string());
        if seen.iter().any(|(l, t)| l == lang && *t == Some(modified)) {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(&path) {
            let _ = games::set_word_list(lang, &text);
            seen.retain(|(l, _)| l != lang);
            seen.push((lang.to_string(), Some(modified)));
        }
    }
    for (lang, _) in SHIPPED_LISTS {
        if own.iter().any(|l| l == lang) || seen.iter().any(|(l, t)| l == lang && t.is_none()) {
            continue;
        }
        if let Some(text) = shipped_word_list(lang) {
            let _ = games::set_word_list(lang, &text);
            seen.retain(|(l, _)| l != lang);
            seen.push((lang.to_string(), None));
        }
    }
}

/// `POST /api/games`: the request of `games::handle` plus `me`, the address
/// of the node whose games these are.
pub(crate) fn api(data_dir: &Path, body: &[u8]) -> (&'static str, String) {
    // One at a time: two open pages must not both answer the same message.
    static LOCK: Mutex<()> = Mutex::new(());
    let Ok(request) = serde_json::from_slice::<serde_json::Value>(body) else { return error("400 Bad Request", "Not a valid request") };
    let me = request["me"].as_str().unwrap_or("");
    if me.len() != 32 || !me.bytes().all(|c| c.is_ascii_hexdigit()) {
        return error("400 Bad Request", "Connect to your node first");
    }
    let _one = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    load_word_lists(data_dir);
    let dir = data_dir.join("games");
    let path = dir.join(format!("{}.json", me.to_ascii_lowercase()));
    let store = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return error("500 Internal Server Error", &format!("The games cannot be read: {e}")),
    };
    let (save, response) = call(&store, &request.to_string());
    if let Some(s) = save {
        let written = std::fs::create_dir_all(&dir).and_then(|()| crate::private_file::write(&path, s.as_bytes(), true));
        // A move that is not on the disk must not be sent.
        if let Err(e) = written {
            return error("500 Internal Server Error", &format!("The games cannot be saved: {e}"));
        }
    }
    ("200 OK", response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    #[test]
    fn shipped_lists_are_the_licensed_files() {
        // The SHA-256 values are the ones in third-party/wordlists/README.md.
        let da = shipped_word_list("da").unwrap();
        let en = shipped_word_list("en").unwrap();
        assert_eq!(hex(&Sha256::digest(da.as_bytes())), "33a1ceb0227d1c746be313659e5ff76954987a311198784f750c835538c9fedd");
        assert_eq!(hex(&Sha256::digest(en.as_bytes())), "834d372e73f845338c2c6ef59dabfcaf476db7bf7838a05a8b21250b48eb445a");
        assert_eq!(da.lines().count(), 476_877);
        assert_eq!(en.lines().count(), 76_637);
    }

    #[test]
    fn host_and_app_paths_give_the_same_fingerprint() {
        // Host: unpacked text; Android: the asset's gzip bytes through JNI (set_word_list_gz).
        for (lang, gz) in SHIPPED_LISTS {
            let via_text = games::set_word_list(lang, &shipped_word_list(lang).unwrap()).unwrap();
            let fp_text = games::word_list_fingerprint(lang).unwrap();
            let via_gz = set_word_list_gz(lang, gz).unwrap();
            assert_eq!(via_text, via_gz);
            assert_eq!(fp_text, games::word_list_fingerprint(lang).unwrap());
        }
        assert!(games::word_languages().iter().any(|(k, _)| k == "da"));
        // One test, because the lists are process-wide: the shipped list is used unless the user has a file.
        let dir = std::env::temp_dir().join(format!("maarse-words-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        load_word_lists(&dir);
        let shipped = games::word_list_fingerprint("en").unwrap();
        std::fs::create_dir_all(dir.join("words")).unwrap();
        std::fs::write(dir.join("words/en.txt"), "CAT\nDOG\nHOUSE\n").unwrap();
        load_word_lists(&dir);
        assert_ne!(games::word_list_fingerprint("en").unwrap(), shipped);
        std::fs::remove_file(dir.join("words/en.txt")).unwrap();
        load_word_lists(&dir);
        assert_eq!(games::word_list_fingerprint("en").unwrap(), shipped);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_linked_device_is_the_same_person() {
        let (dev, acct) = ("d".repeat(32), "e".repeat(32));
        assert!(same_person(&acct).is_empty());
        note_link(&dev, &acct);
        assert_eq!(same_person(&acct), vec![dev.clone()]);
        assert_eq!(same_person(&dev), vec![acct]);
    }

    #[test]
    fn games_are_saved_per_node() {
        let dir = std::env::temp_dir().join(format!("maarse-games-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ask = |me: &str, op: &str| {
            let body = serde_json::json!({ "me": me, "op": op, "peer": "b".repeat(32), "game": "four", "now": 1000 });
            let (status, text) = api(&dir, body.to_string().as_bytes());
            (status, serde_json::from_str::<serde_json::Value>(&text).unwrap())
        };
        let me = "a".repeat(32);
        assert_eq!(ask(&me, "challenge").1["send"].as_array().unwrap().len(), 1);
        assert_eq!(ask(&me, "list").1["games"].as_array().unwrap().len(), 1);
        assert_eq!(ask(&"c".repeat(32), "list").1["games"].as_array().unwrap().len(), 0);
        assert_eq!(ask("../x", "list").0, "400 Bad Request");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
