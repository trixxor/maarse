//! Our data files can be damaged: a failing disk, a crash during a write, an
//! edit by hand. A damaged one is copied to `<name>.damaged` before anything
//! writes over it, the node says so, and what can still be read is used.

use maarse_crypto::PublicIdentity;
use std::fs;
use std::io;
use std::path::Path;

/// A key with a half of only zero bytes is damage, not a key.
pub(super) fn zero_half(key: &[u8]) -> bool {
    key.chunks(32).any(|half| half.iter().all(|b| *b == 0))
}

pub(super) fn keep_copy(dir: &Path, name: &str, bytes: &[u8]) {
    let copy = dir.join(format!("{name}.damaged"));
    match crate::private_file::write(&copy, bytes, true) {
        Ok(()) => eprintln!("[node] {name} is damaged: a copy is kept in {}", copy.display()),
        Err(e) => eprintln!("[node] {name} is damaged, and no copy could be written to {}: {e}", copy.display()),
    }
}

fn read(dir: &Path, name: &str) -> Option<Vec<u8>> {
    match fs::read(dir.join(name)) {
        Ok(bytes) => Some(bytes),
        Err(e) => {
            if e.kind() != io::ErrorKind::NotFound {
                eprintln!("[node] {name} could not be read: {e}");
            }
            None
        }
    }
}

/// A text file of ours; empty if there is none. Of a damaged one (not UTF-8,
/// or with zero bytes) the lines that can still be read.
pub(super) fn read_text(dir: &Path, name: &str) -> String {
    let Some(bytes) = read(dir, name) else { return String::new() };
    if !bytes.contains(&0)
        && let Ok(text) = std::str::from_utf8(&bytes)
    {
        return text.to_string();
    }
    keep_copy(dir, name, &bytes);
    let lines: Vec<&str> = bytes
        .split(|b| *b == b'\n')
        .filter(|l| !l.contains(&0))
        .filter_map(|l| std::str::from_utf8(l).ok())
        .map(|l| l.trim_end_matches('\r'))
        .collect();
    lines.join("\n")
}

/// The contacts in `known.bin`, 64 bytes each. A damaged file is repaired:
/// contacts are appended to it, so a cut off one would put every later one out
/// of step.
pub(super) fn read_contacts(dir: &Path) -> Vec<PublicIdentity> {
    const NAME: &str = "known.bin";
    let Some(bytes) = read(dir, NAME) else { return Vec::new() };
    let mut good = Vec::new();
    let mut sound = bytes.len() % 64 == 0;
    let mut kept = Vec::new();
    for chunk in bytes.chunks_exact(64) {
        match PublicIdentity::from_bytes(chunk).filter(|_| !zero_half(chunk)) {
            Some(identity) => {
                good.push(identity);
                kept.extend_from_slice(chunk);
            }
            None => sound = false,
        }
    }
    if !sound {
        keep_copy(dir, NAME, &bytes);
        if let Err(e) = crate::private_file::write(&dir.join(NAME), &kept, true) {
            eprintln!("[node] {NAME} could not be repaired: {e}");
        }
    }
    good
}

/// Replaces a data file in one step, so a crash leaves the old or the new one.
pub(super) fn write(dir: &Path, name: &str, text: &str) {
    if let Err(e) = crate::private_file::write(&dir.join(name), text.as_bytes(), true) {
        eprintln!("[node] {name} could not be written: {e}");
    }
}
