//! Moving an existing MeshCore user onto the gateway: a private key, or the MeshCore app's
//! "Export Config" file, becomes the person's identity on the radio worker.
//!
//! The export format is not documented by MeshCore. `private_key` (128 hex digits), `channels`
//! (`name`, `secret`) and `contacts` (`public_key`, `name`, `type`, `flags`) are read; every
//! section but the key is optional and everything else is ignored.

use std::{collections::BTreeSet, fs, io, path::Path, sync::Mutex, time::Duration};

/// The largest export accepted (a full contact list is a few hundred KiB).
pub const MAX_BYTES: usize = 1 << 20;
/// The radio worker keeps this many contacts.
const MAX_CONTACTS: usize = 200;
/// Named channels besides Public.
const MAX_CHANNELS: usize = 7;
/// Imported chat contacts that get a conversation, so that they can be written to at once.
const MAX_CONVERSATIONS: usize = 30;

static IMPORTING: Mutex<()> = Mutex::new(());

pub struct Contact {
    key: String,
    name: String,
    kind: u8,
    flags: u8,
}

pub struct Export {
    private_key: String,
    channels: Vec<(String, String)>,
    contacts: Vec<Contact>,
}

fn hex_of_length(value: &str, length: usize) -> bool {
    value.len() == length && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// A channel name as this gateway writes it: lower case letters, digits and dashes.
fn local_channel_name(name: &str) -> String {
    let mut out = String::new();
    for ch in name.trim().trim_start_matches('#').chars() {
        let ch = ch.to_ascii_lowercase();
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            out.push(ch);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.truncate(24);
    out.trim_end_matches('-').to_string()
}

pub fn parse(text: &str) -> Result<Export, &'static str> {
    const NO_KEY: &str = "No private key found. Paste the 128 hex digits, or the MeshCore export with the private key included.";
    if text.len() > MAX_BYTES {
        return Err("The export is too large.");
    }
    let text = text.trim().trim_start_matches('\u{feff}');
    if !text.starts_with('{') {
        let key: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        if !hex_of_length(&key, 128) {
            return Err(NO_KEY);
        }
        return Ok(Export { private_key: key.to_ascii_lowercase(), channels: Vec::new(), contacts: Vec::new() });
    }
    let json: serde_json::Value = serde_json::from_str(text).map_err(|_| "The file is not a valid MeshCore export.")?;
    let private_key = json["private_key"].as_str().filter(|key| hex_of_length(key, 128)).ok_or(NO_KEY)?.to_ascii_lowercase();
    let channels = json["channels"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|channel| {
                    let name = local_channel_name(channel["name"].as_str()?);
                    let secret = channel["secret"].as_str().filter(|key| hex_of_length(key, 32))?;
                    // Public is built in.
                    (!name.is_empty() && name != "public").then(|| (name, secret.to_ascii_lowercase()))
                })
                .collect()
        })
        .unwrap_or_default();
    let mut contacts: Vec<Contact> = json["contacts"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|contact| {
                    let key = contact["public_key"].as_str().filter(|key| hex_of_length(key, 64))?.to_ascii_lowercase();
                    let mut name = String::new();
                    for ch in contact["name"].as_str().unwrap_or("").chars().filter(|c| !c.is_control()) {
                        if name.len() + ch.len_utf8() > 31 {
                            break;
                        }
                        name.push(ch);
                    }
                    let kind = contact["type"].as_u64().filter(|kind| (1..=4).contains(kind)).unwrap_or(1) as u8;
                    let flags = contact["flags"].as_u64().unwrap_or(0) as u8;
                    Some(Contact { key, name, kind, flags })
                })
                .collect()
        })
        .unwrap_or_default();
    // Favourites first, then people, so that they survive the limit.
    contacts.sort_by_key(|contact| (contact.flags & 1 == 0, contact.kind != 1));
    Ok(Export { private_key, channels, contacts })
}

/// The file the radio worker reads: the key on the first line, then one contact per line.
fn worker_request(export: &Export) -> String {
    let mut request = format!("{}\n", export.private_key);
    for contact in export.contacts.iter().take(MAX_CONTACTS) {
        let name: String = contact.name.bytes().map(|byte| format!("{byte:02x}")).collect();
        request.push_str(&format!("{} {} {} {}\n", contact.key, contact.kind, contact.flags, name));
    }
    request
}

/// Adds the exported channels to `channels.txt`. Returns how many were added and how many did not fit.
fn add_channels(node: &Path, channels: &[(String, String)]) -> io::Result<(usize, usize)> {
    let saved = match fs::read_to_string(node.join("channels.txt")) {
        Ok(saved) => saved,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error),
    };
    let mut records: Vec<(String, String)> =
        saved.lines().filter_map(|line| line.split_once(' ')).map(|(name, key)| (name.into(), key.into())).collect();
    let mut names: BTreeSet<String> = records.iter().map(|(name, _)| name.clone()).collect();
    let (mut added, mut skipped) = (0, 0);
    for (name, key) in channels {
        if records.iter().any(|(_, existing)| existing.eq_ignore_ascii_case(key)) {
            continue;
        }
        if records.len() >= MAX_CHANNELS || names.contains(name) {
            skipped += 1;
            continue;
        }
        names.insert(name.clone());
        records.push((name.clone(), key.clone()));
        added += 1;
    }
    if added > 0 {
        let pending = node.join("channels.tmp");
        fs::write(&pending, records.iter().map(|(name, key)| format!("{name} {key}\n")).collect::<String>())?;
        fs::rename(pending, node.join("channels.txt"))?;
    }
    Ok((added, skipped))
}

/// Imports into the person's existing node folder. The radio worker does the key work.
pub fn run(node: &Path, export: &Export) -> Result<serde_json::Value, String> {
    let _guard = IMPORTING.lock().unwrap_or_else(|error| error.into_inner());
    let failed = |error: io::Error| format!("Could not save the import: {error}");
    let result = node.join("import-result.txt");
    let _ = fs::remove_file(&result);
    let pending = node.join("import.tmp");
    crate::private_file::write(&pending, worker_request(export).as_bytes(), true).map_err(failed)?;
    fs::rename(&pending, node.join("import.txt")).map_err(failed)?;
    let mut answer = String::new();
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(100));
        answer = fs::read_to_string(&result).unwrap_or_default();
        if answer.ends_with('\n') {
            break;
        }
    }
    let _ = fs::remove_file(&result);
    let answer = answer.trim();
    let Some(done) = answer.strip_prefix("ok ") else {
        // Never leave a private key waiting on disk.
        let _ = fs::remove_file(node.join("import.txt"));
        return Err(answer.strip_prefix("error ").unwrap_or("The radio worker did not answer. Is it up to date?").to_string());
    };
    let (public_key, contacts) = done.split_once(' ').unwrap_or((done, "0"));
    let (channels, channels_skipped) = add_channels(node, &export.channels).map_err(failed)?;
    for contact in export.contacts.iter().take(MAX_CONTACTS).filter(|contact| contact.kind == 1).take(MAX_CONVERSATIONS) {
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(node.join(format!("direct-{}-history.txt", contact.key)))
            .map_err(failed)?;
    }
    Ok(serde_json::json!({
        "publicKey": public_key,
        "contacts": contacts.parse::<u64>().unwrap_or(0),
        "channels": channels,
        "channelsSkipped": channels_skipped,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bare_key_and_an_export_file_are_read() {
        let key = "Ab".repeat(64);
        let bare = parse(&format!("  {key}\n")).unwrap();
        assert_eq!(bare.private_key, "ab".repeat(64));
        assert!(bare.channels.is_empty() && bare.contacts.is_empty());

        let file = serde_json::json!({
            "private_key": key,
            "channels": [{"name": "Public", "secret": "11".repeat(16)}, {"name": "#Hike Club!", "secret": "22".repeat(16)}],
            "contacts": [
                {"type": 2, "name": "Repeater", "public_key": "33".repeat(32)},
                {"type": 1, "name": "Mette", "public_key": "44".repeat(32), "flags": 1},
                {"type": 1, "name": "broken", "public_key": "44"}
            ]
        });
        let export = parse(&file.to_string()).unwrap();
        assert_eq!(export.channels, vec![("hike-club".to_string(), "22".repeat(16))]);
        assert_eq!(export.contacts.len(), 2);
        assert_eq!(export.contacts[0].name, "Mette");
        assert!(worker_request(&export).lines().nth(1).unwrap().ends_with(" 1 1 4d65747465"));
    }

    #[test]
    fn missing_or_wrong_keys_are_refused() {
        for text in ["", "1234", "{\"name\":\"x\"}", "{\"private_key\":\"12\"}", "{broken"] {
            assert!(parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn channels_fill_the_free_slots_without_replacing_any() {
        let node = std::env::temp_dir().join(format!("maarse-import-{}", std::process::id()));
        fs::create_dir_all(&node).unwrap();
        fs::write(node.join("channels.txt"), format!("home {}\n", "01".repeat(16))).unwrap();
        let channels: Vec<(String, String)> = (0..9).map(|i| (format!("c{i}"), format!("{i:02}").repeat(16))).collect();
        // c1 has the key of "home" and is already there.
        assert_eq!(add_channels(&node, &channels).unwrap(), (6, 2));
        assert_eq!(fs::read_to_string(node.join("channels.txt")).unwrap().lines().count(), 7);
        let _ = fs::remove_dir_all(&node);
    }
}
