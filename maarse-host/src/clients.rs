//! Approved devices of a host: the phones and browsers that may follow it.
//!
//! One shared access key cannot be taken away from one device. So each device
//! gets its own key when it is approved (paired), and the host keeps only a
//! hash of it. Removing a device deletes its entry: that key stops working at
//! once and no other device is touched. The shared key in `access-key.txt`
//! stays as an emergency access (a server without an account, or when pairing
//! fails); see docs/maybe/simple-advanced-build-plan-2026-12-04.md.
//!
//! Pairing: a signed-in device (or the computer itself) asks for a one-time
//! code (six digits, valid for two minutes, one use, five wrong tries). The new
//! device sends the code and a name to `/api/clients/enroll` and receives its
//! own key once.
//!
//! A device key looks like `<id>.<secret>` (the shared key has no dot).

use rand_core::RngCore;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use subtle::ConstantTimeEq;

/// How many devices one host approves.
pub const MAX_CLIENTS: usize = 8;
const FILE: &str = "clients.txt";
const CODE_SECS: u64 = 120;
const MAX_TRIES: u8 = 5;
const MAX_NAME: usize = 40;

struct Client {
    id: String,
    hash: [u8; 32],
    name: String,
    created: u64,
    last_seen: u64,
}

struct Pairing {
    code: String,
    expires: u64,
    tries: u8,
}

#[derive(Default)]
struct State {
    dir: Option<PathBuf>,
    clients: Vec<Client>,
    pairing: Option<Pairing>,
    /// Last time `last_seen` was written to disk, so a busy client does not rewrite the file for every request.
    saved_at: u64,
}

static STATE: Mutex<State> = Mutex::new(State { dir: None, clients: Vec::new(), pairing: None, saved_at: 0 });

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn hash(secret: &str) -> [u8; 32] {
    Sha256::digest(secret.as_bytes()).into()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex32(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

/// A name a person typed: one line, no control characters, at most [`MAX_NAME`] bytes.
fn clean_name(raw: &str) -> String {
    let mut s: String = raw.chars().filter(|c| !c.is_control()).collect();
    s = s.trim().to_string();
    while s.len() > MAX_NAME {
        s.pop();
    }
    if s.is_empty() { "Unnamed device".into() } else { s }
}

/// Reads the list from the data folder. Called once when the web server starts.
pub fn init(dir: &Path) {
    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    st.dir = Some(dir.to_path_buf());
    st.clients.clear();
    if let Ok(text) = std::fs::read_to_string(dir.join(FILE)) {
        for line in text.lines() {
            // id <tab> hash <tab> created <tab> last_seen <tab> name
            let mut f = line.splitn(5, '\t');
            let (Some(id), Some(h), Some(c), Some(l), Some(n)) = (f.next(), f.next(), f.next(), f.next(), f.next()) else { continue };
            let (Some(hash), Ok(created), Ok(last_seen)) = (unhex32(h), c.parse(), l.parse()) else { continue };
            if st.clients.len() < MAX_CLIENTS {
                st.clients.push(Client { id: id.to_string(), hash, name: n.to_string(), created, last_seen });
            }
        }
    }
}

fn save(st: &State) {
    let Some(dir) = &st.dir else { return };
    let mut text = String::new();
    for c in &st.clients {
        text.push_str(&format!("{}\t{}\t{}\t{}\t{}\n", c.id, hex(&c.hash), c.created, c.last_seen, c.name));
    }
    if let Err(e) = crate::private_file::write(&dir.join(FILE), text.as_bytes(), true) {
        eprintln!("The list of approved devices could not be written: {e}");
    }
}

/// Does `given` (the value after `Bearer `) belong to an approved device? Updates its last-seen time.
pub fn verify(given: &str) -> bool {
    let Some((id, secret)) = given.split_once('.') else { return false };
    let h = hash(secret);
    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let t = now();
    // Every entry is compared in the same way, so the time does not tell which id exists.
    let mut found = None;
    for (i, c) in st.clients.iter().enumerate() {
        if bool::from(c.id.as_bytes().ct_eq(id.as_bytes()) & c.hash.ct_eq(&h)) {
            found = Some(i);
        }
    }
    let Some(i) = found else { return false };
    st.clients[i].last_seen = t;
    if t.saturating_sub(st.saved_at) >= 60 {
        st.saved_at = t;
        save(&st);
    }
    true
}

/// A new one-time pairing code, replacing any earlier one.
pub fn new_code() -> (String, u64) {
    let mut b = [0u8; 4];
    rand_core::OsRng.fill_bytes(&mut b);
    let code = format!("{:06}", u32::from_le_bytes(b) % 1_000_000);
    let expires = now() + CODE_SECS;
    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    st.pairing = Some(Pairing { code: code.clone(), expires, tries: 0 });
    (code, expires)
}

#[derive(Debug, PartialEq, Eq)]
pub enum EnrollError {
    /// No code, a wrong code, an expired code or too many tries (one message, so a guess learns nothing).
    BadCode,
    Full,
}

/// Approves a new device when `code` is the current pairing code. Returns `(id, key)`; the key is shown once.
pub fn enroll(code: &str, name: &str) -> Result<(String, String), EnrollError> {
    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let t = now();
    let Some(p) = st.pairing.as_mut() else { return Err(EnrollError::BadCode) };
    if t > p.expires || p.tries >= MAX_TRIES {
        st.pairing = None;
        return Err(EnrollError::BadCode);
    }
    p.tries += 1;
    if !bool::from(p.code.as_bytes().ct_eq(code.trim().as_bytes())) {
        if p.tries >= MAX_TRIES {
            st.pairing = None;
        }
        return Err(EnrollError::BadCode);
    }
    st.pairing = None; // one use
    if st.clients.len() >= MAX_CLIENTS {
        return Err(EnrollError::Full);
    }
    let mut r = [0u8; 24];
    rand_core::OsRng.fill_bytes(&mut r);
    let id = hex(&r[..8]);
    let secret = hex(&r[8..]);
    st.clients.push(Client { id: id.clone(), hash: hash(&secret), name: clean_name(name), created: t, last_seen: t });
    save(&st);
    Ok((id.clone(), format!("{id}.{secret}")))
}

/// Removes a device. Its key stops working at once. False if there is no such device.
pub fn remove(id: &str) -> bool {
    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let before = st.clients.len();
    st.clients.retain(|c| c.id != id);
    let removed = st.clients.len() != before;
    if removed {
        save(&st);
    }
    removed
}

fn esc(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c => o.push(c),
        }
    }
    o
}

/// `{"max":8,"clients":[{"id":…,"name":…,"created":…,"last_seen":…}]}` (never the key or its hash).
pub fn list_json() -> String {
    let st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let items: Vec<String> = st
        .clients
        .iter()
        .map(|c| format!("{{\"id\":\"{}\",\"name\":\"{}\",\"created\":{},\"last_seen\":{}}}", c.id, esc(&c.name), c.created, c.last_seen))
        .collect();
    format!("{{\"max\":{MAX_CLIENTS},\"clients\":[{}]}}", items.join(","))
}

#[cfg(test)]
pub(crate) fn reset_for_test(dir: &Path) {
    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    st.pairing = None;
    drop(st);
    init(dir);
}

#[cfg(test)]
mod tests {
    use super::*;

    // One test: the registry is a process-wide static, so separate tests would trample each other.
    #[test]
    fn pairing_then_use_then_remove() {
        let dir = std::env::temp_dir().join(format!("maarse-clients-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        reset_for_test(&dir);

        assert!(!verify("nobody.secret"), "an unknown key is refused");
        assert_eq!(enroll("123456", "x"), Err(EnrollError::BadCode), "no code asked for yet");

        // A wrong code is refused, and five wrong tries burn the code.
        let (code, _) = new_code();
        let wrong = if code == "000000" { "000001" } else { "000000" };
        for _ in 0..5 {
            assert_eq!(enroll(wrong, "x"), Err(EnrollError::BadCode));
        }
        assert_eq!(enroll(&code, "x"), Err(EnrollError::BadCode), "the code is dead after five wrong tries");

        // A right code works once.
        let (code, _) = new_code();
        let (id, key) = enroll(&code, "Anna's phone").unwrap();
        assert!(verify(&key), "the new key works");
        assert!(!verify(&format!("{id}.wrong")), "a wrong secret does not");
        assert!(!verify(&format!("other.{}", key.split_once('.').unwrap().1)), "the secret under another id does not");
        assert_eq!(enroll(&code, "again"), Err(EnrollError::BadCode), "one use");

        // The list is kept on the disk, and holds no secret.
        let file = std::fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(!file.contains(key.split_once('.').unwrap().1), "only a hash is kept");
        init(&dir);
        assert!(verify(&key), "still approved after a restart");
        assert!(list_json().contains("Anna's phone"));

        // Removing one device stops its key and leaves the others.
        let (code, _) = new_code();
        let (_, key2) = enroll(&code, "Home PC").unwrap();
        assert!(remove(&id));
        assert!(!verify(&key), "the removed device is shut out");
        assert!(verify(&key2), "the other device is untouched");
        assert!(!remove(&id), "removing twice is a no-op");

        // The list is full at MAX_CLIENTS.
        for i in 0..MAX_CLIENTS {
            let (code, _) = new_code();
            match enroll(&code, &format!("d{i}")) {
                Ok(_) => {}
                Err(e) => {
                    assert_eq!(e, EnrollError::Full);
                    break;
                }
            }
        }
        let (code, _) = new_code();
        assert_eq!(enroll(&code, "one too many"), Err(EnrollError::Full));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn names_are_cleaned() {
        assert_eq!(clean_name("  Anna\n"), "Anna");
        assert_eq!(clean_name(""), "Unnamed device");
        assert!(clean_name(&"x".repeat(200)).len() <= MAX_NAME);
    }
}
