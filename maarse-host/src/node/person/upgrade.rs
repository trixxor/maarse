//! Carries an account saved by 0.9.22 or older ("MP2") over to today's format,
//! so the person keeps their address.
//!
//! The master device holds the master secret and signs its new certificate and
//! list itself. A linked device cannot: it shows its old certificate to the
//! devices of its old list, and the master answers with a new link by itself
//! (the device is still on its list, so nothing new is allowed).

use super::*;
use maarse_crypto::person_v1;

/// The old file, kept aside under this name until it has been carried over.
const OLD_FILE: &str = "person.bin.old";
const DONE_FILE: &str = "person.bin.migrated";
/// A linked device asks this often until the master answers.
pub(super) const ASK_EVERY: Duration = Duration::from_secs(120);

enum Old {
    Master(Member),
    Linked(Relink),
}

/// The old file is used up (carried over, or the user chose something else).
pub(super) fn retire(dir: &Path) {
    let _ = fs::rename(dir.join(OLD_FILE), dir.join(DONE_FILE));
}

pub(super) fn carry_over(p: &mut Persons, me: &Address) {
    let path = p.dir.join("person.bin");
    if fs::read(&path).is_ok_and(|b| b.starts_with(b"MP2")) {
        let _ = fs::rename(&path, p.dir.join(OLD_FILE));
    }
    // An account made since wins: the old one stays aside, untouched.
    if path.exists() {
        return;
    }
    match fs::read(p.dir.join(OLD_FILE)).ok().and_then(|b| read(&b, me)) {
        Some(Old::Master(m)) => {
            p.lists.insert(m.person(), m.list.clone());
            p.me = Some(m);
            p.save_member();
            if !p.unsaved.get() {
                retire(&p.dir);
                eprintln!("account carried over from the old format");
            }
        }
        Some(Old::Linked(r)) => {
            p.relink = Some(r);
            p.awaiting = Some(Instant::now() + RELINK_FOR);
        }
        None => {}
    }
}

/// "MP2" | flags (1 master, 2 inbox, 4 old inbox) | [master secret (64)]
/// | certificate | list length (u16) | list | [inbox (35)] | [old inbox (35)]
fn read(b: &[u8], me: &Address) -> Option<Old> {
    if !b.starts_with(b"MP2") {
        return None;
    }
    let flags = *b.get(3)?;
    let mut o = 4;
    let master = if flags & 1 != 0 {
        let s: [u8; 64] = b.get(o..o + 64)?.try_into().ok()?;
        o += 64;
        Some(Identity::from_secret_bytes(&s))
    } else {
        None
    };
    let old_cert = b.get(o..o + person_v1::CERT_LEN)?;
    let (public, index) = person_v1::cert(me, old_cert)?;
    o += person_v1::CERT_LEN;
    let n = u16::from_le_bytes([*b.get(o)?, *b.get(o + 1)?]) as usize;
    o += 2;
    let (version, entries) = person_v1::list_entries(b.get(o..o + n)?)?;
    o += n;
    let entries: Vec<(Address, bool)> = entries.collect();
    let devices: heapless::Vec<Address, MAX_DEVICES> = entries.iter().filter(|e| !e.1).map(|e| e.0).collect();
    if !devices.contains(me) {
        return None;
    }
    let Some(master) = master else {
        return Some(Old::Linked(Relink {
            person: public.address(),
            cert: old_cert.to_vec(),
            ask: devices.iter().copied().filter(|d| d != me).collect(),
            // When the links are up.
            send_at: Some(Instant::now() + Duration::from_secs(20)),
            old: true,
        }));
    };
    if master.address() != public.address() {
        return None;
    }
    let mut chain = |on: bool| -> Option<InboxChain> {
        if !on {
            return None;
        }
        let c = InboxChain::from_bytes(b.get(o..o + INBOX_STATE_LEN)?);
        o += INBOX_STATE_LEN;
        c
    };
    let inbox = chain(flags & 2 != 0);
    let old_inbox = chain(flags & 4 != 0);
    let now = unix_now();
    let cert = DeviceCert::issue(&master, me, index, now);
    let removals = entries.iter().any(|e| e.1);
    let list = DeviceList::issue(&master, next_version(version), now, removals, &devices).ok()?;
    let history_key = inbox.as_ref().map(|c| history_key_of(&master, c.chain));
    Some(Old::Master(Member { master: Some(master), cert, list, inbox, old_inbox, history_key }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(name: &str, file: Option<&dyn Fn(&Address) -> Vec<u8>>) -> (Node, PathBuf) {
        let dir = std::env::temp_dir().join(format!("maarse-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let cfg = super::super::super::file_interop_tests::cfg(dir.clone());
        let mut node = Node::new(&cfg).unwrap();
        if let Some(file) = file {
            fs::write(dir.join("person.bin"), file(&node.addr)).unwrap();
            node = Node::new(&cfg).unwrap();
        }
        (node, dir)
    }

    /// An account file as 0.9.22 wrote it. The list is version 7 and has one removed device.
    fn old_file(master: &Identity, me: &Address, is_master: bool, other: &Address) -> Vec<u8> {
        let mut b = b"MP2".to_vec();
        b.push(is_master as u8 | 2);
        if is_master {
            b.extend_from_slice(&master.to_secret_bytes());
        }
        b.extend_from_slice(&person_v1::issue_cert(master, me, if is_master { 0 } else { 1 }));
        let mut list = 7u32.to_le_bytes().to_vec();
        list.push(3);
        for (d, removed) in [(me, 0u8), (other, 0), (&Address([9; 16]), 1)] {
            list.extend_from_slice(&d.0);
            list.push(removed);
        }
        list.extend_from_slice(&[0; 64]);
        b.extend_from_slice(&(list.len() as u16).to_le_bytes());
        b.extend_from_slice(&list);
        b.extend_from_slice(&InboxChain::new(&mut OsRng, 3, week_now()).to_bytes());
        b
    }

    #[test]
    fn the_master_keeps_its_person_and_saves_it_in_the_new_format() {
        let master = Identity::generate(&mut OsRng);
        let other = Address([5; 16]);
        let (node, dir) = node("carry-master", Some(&|me| old_file(&master, me, true, &other)));
        let m = node.persons.me.as_ref().expect("still a member");
        assert_eq!(m.person(), master.address());
        assert!(m.master.is_some() && m.inbox.is_some() && m.history_key.is_some());
        assert_eq!(m.list.devices.as_slice(), &[node.addr, other]);
        assert!(m.list.removals && m.list.version > 7);
        assert!(fs::read(dir.join("person.bin")).unwrap().starts_with(b"MP3"));
        assert!(!dir.join(OLD_FILE).exists() && dir.join(DONE_FILE).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_account_made_since_is_not_replaced() {
        let master = Identity::generate(&mut OsRng);
        let other = Identity::generate(&mut OsRng);
        let (mut node, dir) = node("carry-new", Some(&|me| old_file(&master, me, true, &other.address())));
        let new = node.persons.me.as_ref().map(|m| m.person());
        fs::write(dir.join(OLD_FILE), old_file(&other, &node.addr, true, &Address([5; 16]))).unwrap();
        node = Node::new(&super::super::super::file_interop_tests::cfg(dir.clone())).unwrap();
        assert_eq!(node.persons.me.as_ref().map(|m| m.person()), new);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_linked_device_is_linked_again_by_its_master() {
        let master = Identity::generate(&mut OsRng);
        let pc_addr = master.address();
        let (mut phone, phone_dir) = node("carry-phone", Some(&|me| old_file(&master, me, false, &pc_addr)));
        assert!(phone.persons.me.is_none());
        let ask = phone.persons.relink.as_ref().expect("asks its master");
        assert_eq!((ask.person, ask.ask.as_slice()), (master.address(), &[pc_addr][..]));
        let old_cert = ask.cert.clone();

        // The master has been carried over and lists the phone.
        let (mut pc, pc_dir) = node("carry-pc", None);
        let list = DeviceList::issue(&master, 8, 1000, false, &[pc.addr, phone.addr]).unwrap();
        let cert = DeviceCert::issue(&master, &pc.addr, 0, 1000);
        let secret = Identity::from_secret_bytes(&master.to_secret_bytes());
        pc.persons.me = Some(Member { master: Some(secret), cert, list, inbox: None, old_inbox: None, history_key: None });
        pc.on_person(phone.addr, op::RELINK, &old_cert);
        let issued = pc.persons.certs.get(&phone.addr).copied().expect("a new certificate");
        let list = pc.persons.me.as_ref().unwrap().list.clone();
        assert!(list.version > 8 && list.contains(&phone.addr));

        phone.on_person(pc_addr, op::LINK_GRANT, &issued.to_bytes());
        phone.on_person(pc_addr, op::LIST, &list.to_bytes());
        assert_eq!(phone.persons.me.as_ref().expect("linked").person(), master.address());
        assert!(!phone_dir.join(OLD_FILE).exists() && phone.persons.relink.is_none());
        let _ = fs::remove_dir_all(&phone_dir);
        let _ = fs::remove_dir_all(&pc_dir);
    }

    #[test]
    fn an_old_certificate_of_a_device_that_is_not_listed_gets_nothing() {
        let master = Identity::generate(&mut OsRng);
        let (mut pc, dir) = node("carry-refuse", None);
        let list = DeviceList::issue(&master, 8, 1000, false, &[pc.addr]).unwrap();
        let cert = DeviceCert::issue(&master, &pc.addr, 0, 1000);
        let secret = Identity::from_secret_bytes(&master.to_secret_bytes());
        pc.persons.me = Some(Member { master: Some(secret), cert, list, inbox: None, old_inbox: None, history_key: None });
        let stranger = Address([4; 16]);
        pc.on_person(stranger, op::RELINK, &person_v1::issue_cert(&master, &stranger, 1));
        assert!(!pc.persons.certs.contains_key(&stranger) && pc.persons.requests.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
