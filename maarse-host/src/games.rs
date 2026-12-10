//! Games between contacts: the rules are in `maarse_hostrules::games`. The
//! host keeps the web client's games (`POST /api/games`), one file per node
//! address in `<data>/games/`; the client sends the messages itself, over its
//! connection to the node. The Android app calls [`call`] and keeps its own.

use maarse_hostrules::games;
use rand_core::{OsRng, RngCore};
use std::path::Path;
use std::sync::Mutex;

/// One request against saved games: (what to save if they changed, answer).
pub fn call(store: &str, request: &str) -> (Option<String>, String) {
    let h = games::handle(store, request, &mut |b| OsRng.fill_bytes(b));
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

/// Word lists for the word game: `<data>/words/<language>.txt` (`da.txt`,
/// `en.txt`), one word per line. Read again when a file changes.
fn load_word_lists(data_dir: &Path) {
    static SEEN: Mutex<Vec<(String, std::time::SystemTime)>> = Mutex::new(Vec::new());
    let Ok(entries) = std::fs::read_dir(data_dir.join("words")) else { return };
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    for e in entries.flatten() {
        let path = e.path();
        let (Some(lang), Some("txt")) = (path.file_stem().and_then(|s| s.to_str()), path.extension().and_then(|s| s.to_str())) else { continue };
        let Some(modified) = e.metadata().ok().and_then(|m| m.modified().ok()) else { continue };
        if seen.iter().any(|(l, t)| l == lang && *t == modified) {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(&path) {
            let _ = games::set_word_list(lang, &text);
            seen.retain(|(l, _)| l != lang);
            seen.push((lang.to_string(), modified));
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
