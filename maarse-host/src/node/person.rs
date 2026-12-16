//! Linked devices (one person, several devices): see
//! `maarse_crypto::person`.
//!
//! * A person is a master identity M from 24 words. One device (the master
//!   device) keeps M's secret and signs a certificate for each device and a
//!   device list. Every device keeps its own identity for routing and
//!   encryption.
//! * Devices say "I am device i of M" in their announce (`APP_PERSON`). The
//!   claim is trusted only after the device's certificate (signed by M) has
//!   been checked; a device sends it before its first message to a new
//!   contact, and answers when asked.
//! * Writing to M: the message goes to the device of M whose announce we
//!   heard last ("newest announce wins"), encrypted to that device.
//! * **Inbox key**: every device of M holds a weekly hash chain. Contacts get
//!   this week's public key with the certificate. When the chosen device does
//!   not answer, the message is kept by post offices **under M**, encrypted
//!   to the inbox, and handed to whichever device of M turns up. Devices of M
//!   also fetch M's mail from M's replica post offices themselves.
//! * Messages from any device of M are shown as from M.
//! * **Sibling sync**: the device that receives a message for M sends a copy
//!   to each of M's other devices, and so does the device that sends one.
//! * **Removing a device**: the master device revokes it in a new device list
//!   and starts a new inbox chain, which the removed device never gets.

use super::{Node, Pending, err_ev, short, unix_now};
use crate::ClientId;
use maarse_core::Address;
use maarse_core::appdata;
use maarse_core::companion::{Command, Event, PersonInfo, error_code, person_op, person_state, text};
use maarse_core::content::{self, person as op};
use maarse_core::router::Proof;
use maarse_crypto::person::{
    self as pc, CERT_LEN, DeviceCert, DeviceList, INBOX_STATE_LEN, InboxChain, InboxPublic, LIST_MAX_LEN, MAX_DEVICES, link_words,
};
use maarse_crypto::{Identity, person_v1, recovery};
use rand_core::{OsRng, RngCore};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long a device waits to be linked.
const AWAIT_FOR: Duration = Duration::from_secs(600);
/// How long a message to a person waits for a device's certificate.
const CERT_WAIT: Duration = Duration::from_secs(60);
/// Text per sibling copy piece (FS-encrypted, with the header).
const PIECE: usize = maarse_crypto::ratchet::MAX_FS_TEXT - content::person::SIBLING_HEADER;
/// Weeks of inbox keys kept back (late mail, senders with an old key).
const KEEP_WEEKS: u16 = 2;
/// How often a device fetches its person's mail from the replicas.
const FETCH_EVERY: Duration = Duration::from_secs(600);
/// The backup the master device writes, and the one a client puts here to
/// restore (in the data folder; see `person_op::BACKUP`).
pub(crate) const BACKUP_FILE: &str = "account-backup.maarse";
pub(crate) const RESTORE_FILE: &str = "account-restore.maarse";

fn week_now() -> u16 {
    pc::week_of(unix_now())
}

/// This device as a member of a person.
pub(super) struct Member {
    /// M's secret, on the master device only.
    master: Option<Identity>,
    cert: DeviceCert,
    list: DeviceList,
    /// The inbox chain from the oldest week kept.
    inbox: Option<InboxChain>,
    /// The previous chain after a removal, until its weeks run out.
    old_inbox: Option<InboxChain>,
    /// Encrypts the sensor history kept on servers; every device of the person
    /// has it, and a removed device does not get the next one.
    history_key: Option<[u8; 32]>,
}

impl Member {
    fn person(&self) -> Address {
        self.cert.person()
    }
    fn siblings<'a>(&'a self, me: &'a Address) -> impl Iterator<Item = Address> + 'a {
        self.list.active().filter(move |a| a != me)
    }
    fn inbox_public(&self) -> Option<InboxPublic> {
        let w = week_now();
        let c = self.inbox.as_ref()?.at(w)?;
        Some(InboxPublic { chain: c.chain, week: w, key: c.public() })
    }
    /// The secret for an inbox message's chain and week.
    fn inbox_secret(&self, chain: u8, week: u16) -> Option<pc::InboxSecret> {
        if week > week_now() + 1 {
            return None;
        }
        [&self.inbox, &self.old_inbox].into_iter().flatten().find(|c| c.chain == chain).and_then(|c| c.at(week)).map(|c| c.secret())
    }
}

/// A message to a person, waiting for a device's certificate.
struct Waiting {
    person: Address,
    client: ClientId,
    req: u16,
    text: Vec<u8>,
    since: Instant,
}

pub(super) struct Persons {
    dir: PathBuf,
    pub(super) me: Option<Member>,
    /// Waiting to be linked until then.
    awaiting: Option<Instant>,
    /// A certificate from a master device, waiting for the device list.
    granted: Option<DeviceCert>,
    /// An inbox chain that came before the device list (while linking).
    granted_inbox: Option<InboxChain>,
    granted_key: Option<[u8; 32]>,
    /// The device that sent `granted_inbox`: it must be on the list we join.
    granted_inbox_from: Option<Address>,
    /// A device list that came before the certificate: over radio the messages of a link can overtake
    /// one another. It is read again when the certificate is there.
    early_list: Option<(Address, Vec<u8>)>,
    /// We were removed and have asked to be linked again (see [`op::RELINK`]).
    relink: Option<Relink>,
    /// On the master device: devices it removed or refused; their requests to
    /// be linked again are ignored.
    refused: HashSet<Address>,
    /// On the master device: requests waiting for the user's answer.
    requests: Vec<Address>,
    /// Checked certificates of other devices: device -> certificate.
    certs: HashMap<Address, DeviceCert>,
    /// Device lists we know (our own person's, and others' sent to us).
    lists: HashMap<Address, DeviceList>,
    /// Claims from announces: device -> (person, when heard).
    claims: HashMap<Address, (Address, Instant)>,
    /// Persons' inbox keys this week, from their devices: person -> key.
    inboxes: HashMap<Address, InboxPublic>,
    /// An inbox key from a device whose certificate has not come yet.
    early_inbox: HashMap<Address, InboxPublic>,
    /// Contacts we have shown our certificate to (this run).
    introduced: HashSet<Address>,
    /// Devices asked for their certificate, and when.
    asked: HashMap<Address, Instant>,
    waiting: Vec<Waiting>,
    /// Sibling copies arriving in pieces: (sibling, id) -> pieces.
    pieces: HashMap<(Address, u32), (u8, u8, Address, Vec<Option<Vec<u8>>>)>,
    /// Mail IDs of inbox messages already opened (mail may come twice: from
    /// a post office and from the replicas).
    seen_mail: HashSet<u32>,
    /// Live sibling copies already shown: (sender device, copy id, peer, hash of the text). A copy that
    /// is delivered again (post office retry, resend) is not shown again.
    seen_siblings: Vec<(Address, u32, Address, u64, Instant)>,
    last_fetch: Option<Instant>,
    /// When the user last sent from a sibling (its sent copies tell us).
    sibling_active: HashMap<Address, Instant>,
    /// Files a sibling is sending us as copies: (file ID, the contact it came from, when told).
    sibling_files: Vec<(u64, Address, Instant)>,
    /// When the user last sent from this device.
    my_active: Option<Instant>,
    /// Contacts told to write to a sibling, and when (at most every 10 min).
    hinted: HashMap<Address, Instant>,
    /// Sync: copies asked from siblings up to this time (Unix s), and when
    /// the first automatic sync is due.
    sync_since: u32,
    auto_sync_at: Option<Instant>,
    /// The last save of our membership failed: tried again, so that deleted
    /// inbox weeks do not stay on the disk.
    unsaved: Cell<bool>,
}

mod upgrade;

/// How long a removed device waits for the answer to its request.
const RELINK_FOR: Duration = Duration::from_secs(7 * 24 * 3600);
const RELINK_FILE: &str = "person-relink.bin";
const REFUSED_FILE: &str = "person-refused.bin";
const CERTS_FILE: &str = "device-certs.bin";

/// What a removed device keeps to ask to be linked again. Only a grant from
/// this same person is accepted while it waits.
struct Relink {
    person: Address,
    /// Our old certificate, as sent to the master.
    cert: Vec<u8>,
    /// The devices the newest list holds: the master device is one of them.
    ask: Vec<Address>,
    /// When to send the request (once per run).
    send_at: Option<Instant>,
    /// The account was saved in the old format (see [`upgrade`]): asked again
    /// until the master answers, and it answers by itself.
    old: bool,
}

/// old certificate (133) | the devices to ask (16 each).
fn read_relink(dir: &Path, me: &Address) -> Option<Relink> {
    let b = fs::read(dir.join(RELINK_FILE)).ok()?;
    let cert = DeviceCert::verify(me, b.get(..CERT_LEN)?).ok()?;
    let ask = b[CERT_LEN..].chunks_exact(16).filter_map(Address::from_slice).collect();
    Some(Relink { person: cert.person(), cert: cert.to_bytes().to_vec(), ask, send_at: Some(Instant::now() + Duration::from_secs(20)), old: false })
}

/// The master device's key for the person's sensor history: a new one with
/// every new inbox chain (a removed device never gets it).
fn history_key_of(master: &Identity, chain: u8) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(b"maarse/history-key/person");
    h.update(master.to_secret_bytes());
    h.update([chain]);
    h.finalize().into()
}

fn read_member(dir: &Path, me: &Address) -> Option<Member> {
    let b = fs::read(dir.join("person.bin")).ok()?;
    // "MP3" | flags (1 master, 2 inbox, 4 old inbox) | [master secret (64)]
    // | certificate | list length (u16) | list | [inbox (35)] | [old inbox (35)]
    if b.len() < 4 || &b[..3] != b"MP3" {
        // Another format: kept aside, not overwritten (it may hold the only
        // copy of a master secret).
        let _ = fs::rename(dir.join("person.bin"), dir.join("person.bin.old"));
        return None;
    }
    let flags = b[3];
    let mut o = 4;
    let master = if flags & 1 != 0 {
        let s: [u8; 64] = b.get(o..o + 64)?.try_into().ok()?;
        o += 64;
        Some(Identity::from_secret_bytes(&s))
    } else {
        None
    };
    let cert = DeviceCert::verify(me, b.get(o..o + CERT_LEN)?).ok()?;
    o += CERT_LEN;
    let n = u16::from_le_bytes([*b.get(o)?, *b.get(o + 1)?]) as usize;
    o += 2;
    let list = DeviceList::verify(&cert.master, b.get(o..o + n)?).ok()?;
    o += n;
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
    let history_key = match &master {
        Some(m) => inbox.as_ref().map(|c| history_key_of(m, c.chain)),
        None if flags & 8 != 0 => b.get(o..o + 32).and_then(|k| k.try_into().ok()),
        None => None,
    };
    Some(Member { master, cert, list, inbox, old_inbox, history_key })
}

impl Persons {
    pub(super) fn load(dir: &Path, me: &Address) -> Self {
        let mut p = Persons {
            dir: dir.to_path_buf(),
            me: None,
            awaiting: None,
            granted: None,
            granted_inbox: None,
            granted_key: None,
            granted_inbox_from: None,
            early_list: None,
            relink: None,
            refused: fs::read(dir.join(REFUSED_FILE)).unwrap_or_default().chunks_exact(16).filter_map(Address::from_slice).collect(),
            requests: Vec::new(),
            certs: HashMap::new(),
            lists: HashMap::new(),
            claims: HashMap::new(),
            inboxes: HashMap::new(),
            early_inbox: HashMap::new(),
            introduced: HashSet::new(),
            asked: HashMap::new(),
            waiting: Vec::new(),
            pieces: HashMap::new(),
            seen_mail: HashSet::new(),
            seen_siblings: Vec::new(),
            last_fetch: None,
            sibling_active: HashMap::new(),
            sibling_files: Vec::new(),
            my_active: None,
            hinted: HashMap::new(),
            sync_since: fs::read_to_string(dir.join("person-sync.txt")).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0),
            // Catch up a little after start-up, when the links are up.
            auto_sync_at: Some(Instant::now() + Duration::from_secs(20)),
            unsaved: Cell::new(false),
        };
        // device (16) | certificate, one after the other.
        let certs = super::datafiles::read_records(dir, CERTS_FILE, 16 + CERT_LEN, |rec| {
            let d = Address::from_slice(&rec[..16])?;
            DeviceCert::verify(&d, &rec[16..]).ok().map(|c| (d, c))
        });
        p.certs.extend(certs);
        upgrade::carry_over(&mut p, me);
        if p.me.is_none() {
            p.me = read_member(dir, me);
        }
        if let Some(m) = &p.me {
            p.lists.insert(m.person(), m.list.clone());
        } else if p.relink.is_none()
            && let Some(r) = read_relink(dir, me)
        {
            p.relink = Some(r);
            p.awaiting = Some(Instant::now() + RELINK_FOR);
        }
        p
    }

    fn save_member(&self) {
        let path = self.dir.join("person.bin");
        let Some(m) = &self.me else {
            let _ = fs::remove_file(path);
            return;
        };
        let mut b = b"MP3".to_vec();
        b.push(m.master.is_some() as u8 | (m.inbox.is_some() as u8) << 1 | (m.old_inbox.is_some() as u8) << 2 | (m.history_key.is_some() as u8) << 3);
        if let Some(s) = &m.master {
            b.extend_from_slice(&s.to_secret_bytes());
        }
        b.extend_from_slice(&m.cert.to_bytes());
        let l = m.list.to_bytes();
        b.extend_from_slice(&(l.len() as u16).to_le_bytes());
        b.extend_from_slice(&l);
        for c in [&m.inbox, &m.old_inbox].into_iter().flatten() {
            b.extend_from_slice(&c.to_bytes());
        }
        if let Some(k) = &m.history_key {
            b.extend_from_slice(k);
        }
        match crate::private_file::write(&path, &b, true) {
            Ok(()) => self.unsaved.set(false),
            Err(e) => {
                if !self.unsaved.replace(true) {
                    eprintln!("the account file could not be saved (trying again): {e}");
                }
            }
        }
    }

    /// Keeps the newest certificate seen from a device.
    fn remember_cert(&mut self, c: DeviceCert) {
        if self.certs.get(&c.device).is_some_and(|o| o.person() == c.person() && o.issued >= c.issued) {
            return;
        }
        self.certs.insert(c.device, c);
        if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(self.dir.join(CERTS_FILE))
        {
            use std::io::Write;
            let _ = f.write_all(&c.device.0);
            let _ = f.write_all(&c.to_bytes());
        }
    }

    fn save_refused(&self) {
        let b: Vec<u8> = self.refused.iter().flat_map(|a| a.0).collect();
        let _ = crate::private_file::write(&self.dir.join(REFUSED_FILE), &b, true);
    }

    /// Stops asking to be linked again.
    fn forget_relink(&mut self) {
        if let Some(r) = self.relink.take() {
            if r.old {
                upgrade::retire(&self.dir);
            }
            self.awaiting = None;
            let _ = fs::remove_file(self.dir.join(RELINK_FILE));
        }
    }

    /// The person a device belongs to (checked certificate, not removed).
    pub(super) fn person_of(&self, device: &Address) -> Option<Address> {
        // Our own devices need no certificate: the device list is signed by
        // our master and already says which devices are ours.
        if let Some(m) = &self.me
            && m.list.contains(device)
        {
            return Some(m.person());
        }
        let c = self.certs.get(device)?;
        let p = c.person();
        // For our own person, the list we are a member by is the newest one.
        let list = self.me.as_ref().filter(|m| m.person() == p).map(|m| &m.list).or_else(|| self.lists.get(&p));
        if list.is_some_and(|l| l.removes(c)) {
            return None;
        }
        Some(p)
    }

    /// Is `a` a person we know devices of?
    fn is_person(&self, a: &Address) -> bool {
        self.claims.values().any(|(p, _)| p == a) || self.certs.values().any(|c| c.person() == *a)
    }
}

/// A version that only grows: the time, or one more than before.
fn next_version(old: u32) -> u32 {
    unix_now().max(old + 1)
}

fn parse_hex_addr(t: &[u8]) -> Option<Address> {
    let s = String::from_utf8_lossy(t).trim().to_lowercase();
    if s.len() != 32 {
        return None;
    }
    let b: Vec<u8> = (0..32).step_by(2).filter_map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect();
    Address::from_slice(&b)
}

/// Who wrote an opened inbox message, and the person (or, for the own weekly
/// key, the node) it was sealed to.
pub(super) struct OpenedInbox {
    pub(super) from: Address,
    pub(super) person: Address,
}

impl Node {
    // ---------- state for clients ----------

    fn person_info(&self) -> PersonInfo {
        let p = &self.persons;
        let mut i = PersonInfo::default();
        if let Some(m) = &p.me {
            i.state = person_state::MEMBER;
            i.master = m.master.is_some();
            i.person = m.person();
            i.index = m.cert.index;
            i.version = m.list.version;
            for d in m.list.active() {
                let _ = i.devices.push((d, false));
            }
        } else if p.awaiting.is_some_and(|t| Instant::now() < t) {
            i.state = if p.relink.is_some() { person_state::RELINK } else { person_state::AWAITING_LINK };
            if let Some(r) = &p.relink {
                i.person = r.person;
            }
            i.words = heapless::Vec::from_slice(link_words(&self.identity.public()).join(" ").as_bytes()).unwrap_or_default();
        }
        i
    }

    fn person_changed(&mut self) {
        let ev = Event::Person(self.person_info());
        self.broadcast(&ev);
    }

    /// Our announce field: "device i of M".
    pub(super) fn person_app_data(&self, v: &mut appdata::AppBuf) {
        if let Some(m) = &self.persons.me {
            appdata::push_person(v, &m.person(), m.cert.index);
        }
    }

    /// An announce heard: remember a device's claim to belong to a person,
    /// and hand it mail we keep for the person.
    pub(super) fn person_on_announce(&mut self, device: Address, app: &[u8]) {
        let Some((person, _)) = appdata::parse(app).person else { return };
        self.persons.claims.insert(device, (person, Instant::now()));
        // A device that says it is ours but is not listed (linked after the
        // backup, or removed while away): showing it our certificate makes it
        // answer with its own, and then it gets the list.
        if self.persons.me.as_ref().is_some_and(|m| m.person() == person && !m.list.contains(&device)) {
            self.introduce(device);
        }
        self.person_mail_turned_up(person, device);
    }

    /// A device of `person` is here: deliver the person's mail to it (after
    /// its certificate has been checked).
    fn person_mail_turned_up(&mut self, person: Address, device: Address) {
        if self.is_own_person(&person) || !self.mailbox.get(&person).is_some_and(|m| !m.is_empty()) {
            return;
        }
        if self.persons.person_of(&device) == Some(person) {
            self.flush_person_mail(person, Some(device));
        } else {
            self.ask_cert(device);
        }
    }

    /// Messages from a device of a person are shown as from the person.
    pub(super) fn person_peer(&self, from: &Address) -> Address {
        let person = self.persons.person_of(from).unwrap_or(*from);
        if person != *from {
            // The games must know that a move from the person can answer a game offered to the device.
            crate::games::note_link(&from.to_string(), &person.to_string());
        }
        person
    }

    // ---------- commands ----------

    /// Commands for linked devices, and sending to a person. Returns the
    /// command if it does not belong here.
    pub(super) fn person_command(&mut self, id: ClientId, cmd: Command) -> Option<Command> {
        match cmd {
            Command::GetPerson => {
                self.send_client(id, &Event::Person(self.person_info()));
                for d in self.persons.requests.clone() {
                    if let Some(ev) = self.relink_event(&d) {
                        self.send_client(id, &ev);
                    }
                }
            }
            Command::PersonSetup { req, op, text: t } => self.person_setup(id, req, op, &t),
            Command::LinkDevice { req, device } => self.link_device(id, req, device),
            Command::SendDirect { req, dest, text: msg } if self.persons.is_person(&dest) && !self.is_own_person(&dest) => {
                self.send_to_person(id, req, dest, msg.to_vec());
            }
            // Files, file limits and calls to a person go to its active device.
            Command::FileBegin { req, dest, size, mime, name } if self.persons.is_person(&dest) && !self.is_own_person(&dest) => match self.device_for(&dest) {
                Some(d) => { self.introduce(d); return Some(Command::FileBegin { req, dest: d, size, mime, name }) }
                None => self.send_client(id, &err_ev(req, error_code::UNKNOWN_DEST, "No device of this person has been checked yet; send a message first")),
            },
            Command::GetFileLimit { dest } if self.persons.is_person(&dest) => {
                return Some(Command::GetFileLimit { dest: self.device_for(&dest).unwrap_or(dest) });
            }
            Command::SendCall { dest, data } if self.persons.is_person(&dest) && !self.is_own_person(&dest) => {
                return Some(Command::SendCall { dest: self.device_for(&dest).unwrap_or(dest), data });
            }
            Command::SendDirect { req, dest, text: msg } => {
                // An ordinary contact: show who we are first, so the reply
                // and our other devices fit together.
                self.introduce(dest);
                return Some(Command::SendDirect { req, dest, text: msg });
            }
            other => return Some(other),
        }
        None
    }

    /// This device is one of a person's devices.
    pub(super) fn is_linked_device(&self) -> bool {
        self.persons.me.is_some()
    }

    /// The key that signs and encrypts our sensor history on servers.
    pub(super) fn history_key(&self) -> [u8; 32] {
        if let Some(k) = self.persons.me.as_ref().and_then(|m| m.history_key) {
            return k;
        }
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        h.update(b"maarse/history-key/device");
        h.update(self.identity.to_secret_bytes());
        h.finalize().into()
    }

    /// What a sensor needs to take this person as its owner: the master public
    /// identity (64 bytes) and the signed device list.
    pub(super) fn sensor_owner_info(&self) -> Option<Vec<u8>> {
        let m = self.persons.me.as_ref()?;
        let mut v = m.cert.master.to_bytes().to_vec();
        v.extend_from_slice(&m.list.to_bytes());
        Some(v)
    }

    pub(super) fn is_own_person(&self, a: &Address) -> bool {
        self.persons.me.as_ref().is_some_and(|m| m.person() == *a)
    }

    fn person_setup(&mut self, id: ClientId, req: u16, op_: u8, t: &[u8]) {
        let fail = |s: &mut Self, e: &str| s.send_client(id, &err_ev(req, error_code::BAD_FRAME, e));
        match op_ {
            person_op::CREATE | person_op::RESTORE => {
                if self.persons.me.is_some() {
                    return fail(self, "This device already belongs to a person (leave it first)");
                }
                let (phrase, master) = if op_ == person_op::CREATE {
                    let mut e = [0u8; recovery::ENTROPY_LEN];
                    OsRng.fill_bytes(&mut e);
                    let phrase = recovery::entropy_to_phrase(&e).to_string();
                    let Ok(m) = recovery::identity_from_phrase(&phrase, "") else { return fail(self, "Could not make the phrase") };
                    (Some(phrase), m)
                } else {
                    let words = String::from_utf8_lossy(t).split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
                    match recovery::identity_from_phrase(&words, "") {
                        Ok(m) => (None, m),
                        Err(e) => return fail(self, &format!("The phrase is not valid: {e:?}")),
                    }
                };
                let now = unix_now();
                let cert = DeviceCert::issue(&master, &self.addr, 0, now);
                // Restored from the words: what was linked before is not named
                // any more, so contacts must be told.
                let restored = op_ == person_op::RESTORE;
                let Ok(list) = DeviceList::issue(&master, next_version(0), now, restored, &[self.addr]) else {
                    return fail(self, "Could not sign the device list");
                };
                // A restored person starts a new chain: the old devices are
                // linked again (or removed) from here.
                let inbox = InboxChain::new(&mut OsRng, (OsRng.next_u32() & 0xff) as u8, week_now());
                self.persons.lists.insert(master.address(), list.clone());
                self.log(format!("this device is now the master device of {}", short(&master.address())));
                let history_key = Some(history_key_of(&master, inbox.chain));
                self.persons.me = Some(Member { master: Some(master), cert, list, inbox: Some(inbox), old_inbox: None, history_key });
                self.persons.forget_relink();
                self.persons.awaiting = None;
                self.persons.save_member();
                if let Some(p) = phrase {
                    self.send_client(id, &Event::PersonPhrase { phrase: text(p.as_bytes()) });
                }
                self.person_changed();
                self.announce();
            }
            person_op::AWAIT_LINK => {
                if self.persons.me.is_some() {
                    return fail(self, "This device already belongs to a person (leave it first)");
                }
                self.persons.forget_relink();
                self.persons.awaiting = Some(Instant::now() + AWAIT_FOR);
                self.persons.granted = None;
                self.persons.granted_inbox = None;
                self.persons.early_list = None;
                self.person_changed();
                // The master device needs our keys: tell everyone who we are.
                self.announce();
            }
            person_op::CANCEL => {
                self.persons.forget_relink();
                self.persons.awaiting = None;
                self.persons.granted = None;
                self.person_changed();
            }
            person_op::LEAVE => {
                self.persons.me = None;
                self.persons.save_member();
                self.log("this device no longer belongs to a person");
                self.person_changed();
                self.announce();
            }
            person_op::BACKUP => self.person_backup(id, req),
            person_op::SYNC => {
                if self.persons.me.is_none() {
                    return fail(self, "This device does not belong to a person");
                }
                self.person_sync();
                self.send_client(id, &Event::Log { text: text(b"Syncing with the other devices and the post offices") });
            }
            person_op::MESHCORE_PROOF => {
                let (raw, operation): (&[u8], &[u8]) = match t {
                    [0, challenge @ ..] => (challenge, b"access"),
                    [1, challenge @ ..] => (challenge, b"ensure"),
                    [2, challenge @ ..] => (challenge, b"announce"),
                    [3, challenge @ ..] => (challenge, b"scan"),
                    [4, challenge @ ..] => (challenge, b"scan-results"),
                    [5, challenge @ ..] => (challenge, b"public-history"),
                    [8, challenge @ ..] => (challenge, b"direct-list"),
                    [12, challenge @ ..] => (challenge, b"channel-list"),
                    [6 | 7 | 9 | 10 | 11 | 13 | 14 | 15 | 16 | 17 | 18 | 19 | 20, rest @ ..] if rest.len() > 32 => (&rest[..32], &rest[32..]),
                    _ => return fail(self, "Invalid MeshCore operation"),
                };
                let Ok(challenge) = <&[u8; 32]>::try_from(raw) else {
                    return fail(self, "Invalid MeshCore challenge");
                };
                let Some(member) = self.persons.me.as_ref() else {
                    return fail(self, "This device does not belong to a person");
                };
                let signature = maarse_crypto::meshcore_access::sign_request(&self.identity, challenge, operation, &member.person());
                let mut proof = Vec::new();
                proof.extend_from_slice(&self.identity.public().to_bytes());
                proof.extend_from_slice(&member.cert.to_bytes());
                proof.extend_from_slice(&signature);
                proof.extend_from_slice(&member.list.to_bytes());
                let size = maarse_core::companion::MAX_TEXT;
                for (index, chunk) in proof.chunks(size).enumerate() {
                    self.send_client(id, &Event::MeshCoreProof {
                        req, offset: (index * size) as u16, total: proof.len() as u16, data: text(chunk),
                    });
                }
            }
            person_op::RESTORE_BACKUP => self.person_restore_backup(id, req, t),
            person_op::REFUSE_LINK => match parse_hex_addr(t) {
                Some(d) => {
                    self.persons.requests.retain(|a| *a != d);
                    self.persons.refused.insert(d);
                    self.persons.save_refused();
                }
                None => fail(self, "Give the device's address (32 hex characters)"),
            },
            person_op::REMOVE => match parse_hex_addr(t) {
                Some(d) => self.remove_device(id, req, d),
                None => fail(self, "Give the device's address (32 hex characters)"),
            },
            _ => fail(self, "Unknown operation"),
        }
    }

    fn link_device(&mut self, id: ClientId, req: u16, device: Address) {
        let fail = |s: &mut Self, e: &str| s.send_client(id, &err_ev(req, error_code::UNKNOWN_DEST, e));
        let Some(m) = self.persons.me.as_ref() else { return fail(self, "This device does not belong to a person") };
        let Some(master) = m.master.as_ref() else {
            return fail(self, "Only the master device can link devices");
        };
        let Some(pubkey) = self.known.get(&device).copied() else {
            return fail(self, "The new device has not been heard yet: choose \"Link to an account\" on it and keep it open");
        };
        let mut devices: Vec<Address> = m.list.active().filter(|d| *d != device).collect();
        if devices.len() >= MAX_DEVICES {
            return fail(self, "The person already has 4 devices");
        }
        let used: Vec<u8> = devices.iter().filter_map(|d| self.persons.certs.get(d).map(|c| c.index)).collect();
        let index = (1..=255u8).find(|i| !used.contains(i)).unwrap_or(1);
        devices.push(device);
        // Later than every certificate before it, whatever the clock says.
        let issued = unix_now().max(m.list.issued_until + 1);
        let cert = DeviceCert::issue(master, &device, index, issued);
        let Ok(list) = DeviceList::issue(master, next_version(m.list.version), issued, m.list.removals, &devices) else {
            return fail(self, "Could not sign the device list");
        };
        self.persons.requests.retain(|a| *a != device);
        if self.persons.refused.remove(&device) {
            self.persons.save_refused();
        }
        self.send_link(cert, list);
        let words = link_words(&pubkey).join(" ");
        self.log(format!("linked {} as device {index} ({words})", short(&device)));
        self.broadcast(&Event::DeviceLinked { device, index, words: heapless::Vec::from_slice(words.as_bytes()).unwrap_or_default() });
        self.person_changed();
    }

    fn remove_device(&mut self, id: ClientId, req: u16, device: Address) {
        let fail = |s: &mut Self, e: &str| s.send_client(id, &err_ev(req, error_code::UNKNOWN_DEST, e));
        let me = self.addr;
        let Some(m) = self.persons.me.as_ref() else { return fail(self, "This device does not belong to a person") };
        let Some(master) = m.master.as_ref() else { return fail(self, "Only the master device can remove devices") };
        if device == me {
            return fail(self, "The master device cannot remove itself (use \"Remove this device\")");
        }
        if !m.list.contains(&device) {
            return fail(self, "That device is not one of the person's devices");
        }
        let devices: Vec<Address> = m.list.active().filter(|d| *d != device).collect();
        let Ok(list) = DeviceList::issue(master, next_version(m.list.version), m.list.issued_until, true, &devices) else {
            return fail(self, "Could not sign the device list");
        };
        let person = m.person();
        let old = m.inbox.clone();
        let chain = old.as_ref().map_or(1, |c| c.chain.wrapping_add(1));
        let fresh = InboxChain::new(&mut OsRng, chain, week_now());
        if let Some(me) = self.persons.me.as_mut() {
            me.list = list.clone();
            me.old_inbox = old.and_then(|c| c.at(week_now().saturating_sub(KEEP_WEEKS).max(c.week)));
            me.inbox = Some(fresh.clone());
            me.history_key = me.master.as_ref().map(|m| history_key_of(m, fresh.chain));
        }
        self.persons.lists.insert(person, list.clone());
        self.persons.save_member();
        self.persons.refused.insert(device);
        self.persons.save_refused();
        // The new chain to the remaining devices; the list to all, including
        // the removed one, so it knows.
        for d in list.active().filter(|d| *d != me).collect::<Vec<_>>() {
            self.send_inbox_state(d, &fresh);
        }
        self.send_list_to_all(&list);
        let mut l = vec![content::PERSON, op::LIST];
        l.extend_from_slice(&list.to_bytes());
        let _ = self.send_sealed(device, &l, Pending::Message);
        // Contacts get the new list and inbox key with our next message.
        self.persons.introduced.clear();
        self.log(format!("removed device {} from {}; new inbox chain {chain}", short(&device), short(&person)));
        self.person_changed();
    }

    fn send_inbox_state(&mut self, device: Address, c: &InboxChain) {
        let mut b = vec![content::PERSON, op::INBOX_STATE];
        b.extend_from_slice(&c.to_bytes());
        if let Some(k) = self.persons.me.as_ref().and_then(|m| m.history_key) {
            b.extend_from_slice(&k);
        }
        // As a message: a sibling that is away gets it from a post office.
        let _ = self.send_sealed(device, &b, Pending::Message);
    }

    fn send_list_to_all(&mut self, list: &DeviceList) {
        let mut l = vec![content::PERSON, op::LIST];
        l.extend_from_slice(&list.to_bytes());
        let me = self.addr;
        for d in list.active().filter(|d| *d != me).collect::<Vec<_>>() {
            let _ = self.send_sealed(d, &l, Pending::Message);
        }
        // The sensors we manage take the new list too (a lost phone is removed from them).
        self.sensors_push_list(&list.to_bytes());
    }


    // ---------- backup of the master (v2) ----------

    /// Writes `account-backup.maarse`: the master secret, the inbox chain and
    /// the device list, encrypted with a fresh 6-word code (sent once).
    fn person_backup(&mut self, id: ClientId, req: u16) {
        let fail = |s: &mut Self, e: &str| s.send_client(id, &err_ev(req, error_code::BAD_FRAME, e));
        let Some(m) = &self.persons.me else { return fail(self, "This device does not belong to a person") };
        let Some(master) = &m.master else { return fail(self, "Only the master device can make a backup") };
        // version (1) | master device (16) | master secret (64) | inbox (35) | list length (u16) | list
        let mut plain = vec![1u8];
        plain.extend_from_slice(&self.addr.0);
        plain.extend_from_slice(&master.to_secret_bytes());
        plain.extend_from_slice(&m.inbox.as_ref().map(|c| c.to_bytes()).unwrap_or([0; INBOX_STATE_LEN]));
        let l = m.list.to_bytes();
        plain.extend_from_slice(&(l.len() as u16).to_le_bytes());
        plain.extend_from_slice(&l);
        let code = pc::backup_code(&mut OsRng);
        let mut out = vec![0u8; plain.len() + pc::BACKUP_OVERHEAD];
        let Some(n) = pc::backup_seal(&code, &mut OsRng, &plain, &mut out) else { return fail(self, "Could not encrypt the backup") };
        if let Err(e) = crate::private_file::write(&self.data_dir.join(BACKUP_FILE), &out[..n], true) {
            return fail(self, &format!("Could not write the backup: {e}"));
        }
        self.log(format!("account backup written to {BACKUP_FILE}"));
        self.send_client(id, &Event::PersonBackup { code: text(code.as_bytes()) });
    }

    /// Becomes the master device from `account-restore.maarse` and the code.
    fn person_restore_backup(&mut self, id: ClientId, req: u16, code: &[u8]) {
        let fail = |s: &mut Self, e: &str| s.send_client(id, &err_ev(req, error_code::BAD_FRAME, e));
        if self.persons.me.as_ref().is_some_and(|m| m.master.is_some()) {
            return fail(self, "This device is already a master device");
        }
        let path = self.data_dir.join(RESTORE_FILE);
        let Ok(file) = fs::read(&path) else { return fail(self, "No backup file was given") };
        let mut plain = vec![0u8; file.len()];
        let Some(n) = pc::backup_open(&String::from_utf8_lossy(code), &file, &mut plain) else {
            return fail(self, "Wrong code, or the file is damaged");
        };
        let p = &plain[..n];
        if p.len() < 1 + 16 + 64 + INBOX_STATE_LEN + 2 || p[0] != 1 {
            return fail(self, "Unknown backup format");
        }
        let old_master = Address::from_slice(&p[1..17]).unwrap_or_default();
        let secret: [u8; 64] = p[17..81].try_into().unwrap_or([0; 64]);
        let master = Identity::from_secret_bytes(&secret);
        let old_inbox = InboxChain::from_bytes(&p[81..81 + INBOX_STATE_LEN]);
        let o = 81 + INBOX_STATE_LEN;
        let ln = u16::from_le_bytes([p[o], p[o + 1]]) as usize;
        let Some(old_list) = p.get(o + 2..o + 2 + ln).and_then(|b| DeviceList::verify(&master.public(), b).ok()) else {
            return fail(self, "The device list in the backup is not valid");
        };
        let _ = fs::remove_file(&path);
        // The old master device is removed (it may be lost or stolen); the
        // other devices stay. Devices linked after the backup are not named:
        // they ask to be linked again.
        let me = self.addr;
        let mut devices: Vec<Address> = old_list.active().filter(|d| *d != me && *d != old_master).collect();
        if devices.len() >= MAX_DEVICES {
            return fail(self, "The backup's device list is full");
        }
        let used: Vec<u8> = devices.iter().filter_map(|d| self.persons.certs.get(d).map(|c| c.index)).collect();
        let index = (0..=255u8).find(|i| !used.contains(i)).unwrap_or(0);
        devices.push(me);
        let issued = unix_now().max(old_list.issued_until + 1);
        let cert = DeviceCert::issue(&master, &me, index, issued);
        let removals = old_list.removals || (old_master != me && old_list.contains(&old_master));
        let Ok(list) = DeviceList::issue(&master, next_version(old_list.version), issued, removals, &devices) else {
            return fail(self, "Could not sign the device list");
        };
        let chain = old_inbox.as_ref().map_or(1, |c| c.chain.wrapping_add(1));
        let fresh = InboxChain::new(&mut OsRng, chain, week_now());
        let person = master.address();
        self.persons.lists.insert(person, list.clone());
        let history_key = Some(history_key_of(&master, fresh.chain));
        self.persons.me = Some(Member {
            history_key,
            master: Some(master),
            cert,
            list: list.clone(),
            inbox: Some(fresh.clone()),
            old_inbox: old_inbox.and_then(|c| c.at(week_now().saturating_sub(KEEP_WEEKS).max(c.week))),
        });
        self.persons.forget_relink();
        self.persons.awaiting = None;
        self.persons.save_member();
        if old_master != me {
            self.persons.refused.insert(old_master);
            self.persons.save_refused();
        }
        // The others learn the new list first, then the new chain.
        self.send_list_to_all(&list);
        for d in list.active().filter(|d| *d != me).collect::<Vec<_>>() {
            self.send_inbox_state(d, &fresh);
        }
        if old_master != me {
            let mut l = vec![content::PERSON, op::LIST];
            l.extend_from_slice(&list.to_bytes());
            let _ = self.send_sealed(old_master, &l, Pending::Control);
        }
        self.persons.introduced.clear();
        self.log(format!("restored {} from a backup; this is the master device now", short(&person)));
        self.person_changed();
        self.announce();
    }

    // ---------- sending to a person ----------

    /// Our certificate, inbox key and (after a removal) device list to a
    /// contact, once per run.
    fn introduce(&mut self, peer: Address) {
        let Some(m) = &self.persons.me else { return };
        if !self.known.contains_key(&peer) || !self.persons.introduced.insert(peer) {
            return;
        }
        let mut c = vec![content::PERSON, op::CERT];
        c.extend_from_slice(&m.cert.to_bytes());
        let inbox = m.inbox_public();
        let list = m.list.removals.then(|| m.list.to_bytes());
        let _ = self.send_sealed(peer, &c, Pending::Control);
        if let Some(ip) = inbox {
            let mut b = vec![content::PERSON, op::INBOX_PUB];
            b.extend_from_slice(&ip.to_bytes());
            let _ = self.send_sealed(peer, &b, Pending::Control);
        }
        if let Some(l) = list {
            let mut b = vec![content::PERSON, op::LIST];
            b.extend_from_slice(&l);
            let _ = self.send_sealed(peer, &b, Pending::Control);
        }
    }

    /// The device of `person` to write to: checked certificate, newest announce.
    fn device_for(&self, person: &Address) -> Option<Address> {
        let p = &self.persons;
        p.claims
            .iter()
            .filter(|(d, (pp, _))| pp == person && p.person_of(d) == Some(*person) && self.known.contains_key(d))
            .max_by_key(|(_, (_, t))| *t)
            .map(|(d, _)| *d)
            .or_else(|| {
                p.certs.values().filter(|c| c.person() == *person && p.person_of(&c.device).is_some()).map(|c| c.device).find(|d| self.known.contains_key(d))
            })
    }

    /// What each checked device of `person` that proves delivery would send
    /// back for `sealed`.
    pub(super) fn person_proofs(&self, person: &Address, sealed: &[u8]) -> Vec<Proof> {
        let p = &self.persons;
        p.claims
            .keys()
            .chain(p.certs.values().filter(|c| c.person() == *person).map(|c| &c.device))
            .filter(|d| p.person_of(d) == Some(*person))
            .filter_map(|d| self.proof_from(d, sealed))
            .collect()
    }

    #[cfg(test)]
    pub(super) fn account_for_test(&self) -> Option<Address> {
        self.persons.me.as_ref().map(|m| m.person())
    }

    #[cfg(test)]
    pub(super) fn account_key_for_test(&self, person: &Address) -> Option<InboxPublic> {
        self.persons.inboxes.get(person).copied()
    }

    fn send_to_person(&mut self, id: ClientId, req: u16, person: Address, msg: Vec<u8>) {
        if msg.len() > maarse_crypto::ratchet::MAX_FS_TEXT - 1 {
            return self.send_client(id, &err_ev(req, error_code::TOO_LARGE, "The message is too long"));
        }
        if let Some(device) = self.device_for(&person) {
            return self.person_deliver(id, req, person, device, &msg);
        }
        // Only unchecked claims: ask the newest device for its certificate.
        let newest = self.persons.claims.iter().filter(|(_, (p, _))| *p == person).max_by_key(|(_, (_, t))| *t).map(|(d, _)| *d);
        let Some(device) = newest else {
            return self.send_client(id, &err_ev(req, error_code::UNKNOWN_DEST, "No device of this person has been heard"));
        };
        self.ask_cert(device);
        self.persons.waiting.push(Waiting { person, client: id, req, text: msg, since: Instant::now() });
        let t = format!("Checking that {} belongs to {} …", short(&device), short(&person));
        self.send_client(id, &Event::Log { text: text(t.as_bytes()) });
    }

    fn ask_cert(&mut self, device: Address) {
        if !self.known.contains_key(&device) || self.persons.asked.get(&device).is_some_and(|t| t.elapsed() < Duration::from_secs(20)) {
            return;
        }
        self.persons.asked.insert(device, Instant::now());
        let _ = self.send_sealed(device, &[content::PERSON, op::CERT_REQUEST], Pending::Control);
    }

    fn person_deliver(&mut self, id: ClientId, req: u16, person: Address, device: Address, msg: &[u8]) {
        self.introduce(device);
        let plain = content::text(msg);
        match self.send_sealed(device, &plain, Pending::Message) {
            Ok(msg_id) => {
                // If the device does not answer, the post offices keep the
                // message under the person, for whichever device turns up.
                if let Some(ip) = self.persons.inboxes.get(&person).copied()
                    && ip.week + KEEP_WEEKS >= week_now()
                {
                    let mut out = [0u8; 255];
                    if let Ok(n) = pc::seal_inbox(&self.identity, &person, &ip, &mut OsRng, &plain, &mut out)
                        && Node::fits_deposit(n)
                        && let Some(o) = self.outbox.get_mut(&msg_id)
                    {
                        o.dest = person;
                        o.mail_sealed = out[..n].to_vec();
                        // The proof comes from whichever device reads it
                        // (`person_proofs`), not from the one written to.
                        o.mail_proof = None;
                    }
                }
                self.log(format!("message to {} via device {}", short(&person), short(&device)));
                self.send_client(id, &Event::Sent { req, msg_id });
                self.hist_sent(id, crate::history::KIND_DIRECT, person, msg_id, msg);
                self.person_sent(person, msg);
            }
            Err(e) => self.send_client(id, &err_ev(req, error_code::UNKNOWN_DEST, e)),
        }
    }

    /// Messages to a person whose certificate has now been checked, or that
    /// waited too long.
    fn person_flush(&mut self) {
        let waiting = std::mem::take(&mut self.persons.waiting);
        for w in waiting {
            if let Some(device) = self.device_for(&w.person) {
                self.person_deliver(w.client, w.req, w.person, device, &w.text);
            } else if w.since.elapsed() > CERT_WAIT {
                self.send_client(w.client, &err_ev(w.req, error_code::UNKNOWN_DEST, "No device of this person could be checked"));
            } else {
                self.persons.waiting.push(w);
            }
        }
    }

    /// Housekeeping: messages waiting for a certificate time out, old inbox
    /// weeks are forgotten, and our person's mail is fetched now and then.
    pub(super) fn person_maintain(&mut self) {
        if !self.persons.waiting.is_empty() {
            self.person_flush();
        }
        if self.persons.awaiting.is_some_and(|t| Instant::now() >= t) {
            self.persons.forget_relink();
            self.persons.awaiting = None;
            self.persons.granted = None;
            self.person_changed();
        }
        if self.persons.relink.as_ref().and_then(|r| r.send_at).is_some_and(|t| Instant::now() >= t) {
            self.send_relink();
        }
        if self.persons.me.is_some() && self.persons.auto_sync_at.is_some_and(|t| Instant::now() >= t) {
            self.persons.auto_sync_at = None;
            self.person_sync();
        }
        let keep_from = week_now().saturating_sub(KEEP_WEEKS);
        let mut changed = false;
        if let Some(m) = self.persons.me.as_mut() {
            if let Some(c) = &m.inbox
                && c.week < keep_from
            {
                // Forward secrecy, a week at a time: the old K(n) is gone.
                m.inbox = c.at(keep_from);
                changed = true;
            }
            if let Some(c) = &m.old_inbox
                && c.week + KEEP_WEEKS < week_now()
            {
                m.old_inbox = None;
                changed = true;
            }
        }
        if changed || self.persons.unsaved.get() {
            self.persons.save_member();
        }
        if let Some(person) = self.persons.me.as_ref().map(|m| m.person())
            && self.persons.last_fetch.is_none_or(|t| t.elapsed() >= FETCH_EVERY)
            && self.tx.is_some()
        {
            self.persons.last_fetch = Some(Instant::now());
            self.fetch_mail(person, Vec::new());
        }
    }

    // ---------- mail for a person ----------

    /// Mail for `person` that we keep: hand it to a checked device of the
    /// person (the one that turned up, or the newest). Delivery is
    /// acknowledged by that device; the mail ID stays the person's.
    pub(super) fn flush_person_mail(&mut self, person: Address, device: Option<Address>) -> bool {
        let Some(device) = device.filter(|d| self.persons.person_of(d) == Some(person)).or_else(|| self.device_for(&person)) else {
            return false;
        };
        if !self.router.has_route(&device) && !self.known.contains_key(&device) {
            return false;
        }
        if self.mailbox.get(&person).is_none_or(|m| m.is_empty()) {
            return true;
        }

        // A device that signs for bundles gets them that way (only then is a
        // forged acknowledgement not enough to delete the mail).
        let signs = self.signs.contains(&device) && self.caps.get(&device).is_some_and(|c| c & maarse_core::appdata::CAP_BUNDLE != 0);
        let (bundled, items) = self.due_mail(person, device, signs);
        if !bundled.is_empty() || !items.is_empty() {
            self.log(format!("mailbox: {} message(s) for {} to its device {}", bundled.len() + items.len(), short(&person), short(&device)));
        }
        self.send_bundles(person, device, &bundled);
        for (stored, sealed) in items {
            let now = self.now_ms();
            if let Ok((msg_id, actions)) = self.router.send_direct(device, &sealed, super::token(), now) {
                self.awaiting.insert(msg_id, Pending::MailDelivery(person));
                self.mail_alias.insert(msg_id, stored);
                self.apply(actions.into_iter().collect());
            }
        }
        true
    }

    /// A `MailSync` from a device that says it belongs to a person.
    pub(super) fn person_mail_sync(&mut self, asker: Address, named: bool) {
        let Some((person, _)) = self.persons.claims.get(&asker).copied() else { return };
        if named && !self.is_own_person(&person) {
            self.fetch_mail(person, Vec::new());
        }
        self.mail_asked_for(person);
        self.person_mail_turned_up(person, asker);
    }

    /// Opens fetched mail for our person. Replica copies expire after their TTL.
    pub(super) fn person_mail_fetched(&mut self, recipient: Address, items: &[Vec<u8>]) -> bool {
        if !self.is_own_person(&recipient) {
            return false;
        }
        for sealed in items {
            self.open_direct(sealed.clone(), 0, true);
        }
        if !items.is_empty() {
            self.log(format!("fetched {} message(s) for our person from its replicas", items.len()));
        }
        true
    }

    /// An inbox message (first byte `0xF2`) for our person or our own weekly
    /// key. `None` if it is not one (the caller tries the other formats).
    pub(super) fn try_open_inbox(&mut self, payload: &[u8], hops: u8) -> Option<Result<OpenedInbox, maarse_crypto::seal::CryptoError>> {
        let (chain, week) = pc::inbox_header(payload)?;
        // Two keys can fit: the account's inbox, and the node's own weekly key
        // (mailkey.rs), where the node's address plays the part of the person.
        // The own key is also tried by a node that has since joined an account.
        let account = self.persons.me.as_ref().and_then(|m| Some((m.person(), m.inbox_secret(chain, week)?)));
        let own = self.mailkeys.secret(chain, week).map(|s| (self.addr, s));
        let mut out = [0u8; 256];
        let known = &self.known;
        let mut failed = None;
        let mut opened = None;
        for (person, secret) in [account, own].into_iter().flatten() {
            match pc::open_inbox(&secret, &person, payload, |a| known.get(a).copied(), &mut out) {
                Ok((from, n)) => {
                    opened = Some((from, n, person));
                    break;
                }
                Err(e) => {
                    failed.get_or_insert(e);
                }
            }
        }
        let Some((from, n, person)) = opened else { return failed.map(Err) };
        let result = OpenedInbox { from, person };
        let solo = self.persons.me.is_none();
        // The key the sender should be using. With an account, mail to our own
        // key never used it.
        let current = match self.persons.me.as_ref() {
            Some(m) => m.inbox.as_ref().map(|c| c.chain).filter(|_| person == m.person()),
            None => self.mailkeys.chain_id(),
        };
        if !self.persons.seen_mail.insert(maarse_core::mail::mail_id(&person, payload)) {
            return Some(Ok(result));
        }
        if self.persons.seen_mail.len() > 4096 {
            self.persons.seen_mail.clear();
        }
        if current != Some(chain) {
            // The sender has an old inbox key: send it the new one.
            if solo {
                self.mailkeys.forget_told(&from);
                self.mailkey_introduce(from);
            } else {
                self.persons.introduced.remove(&from);
                self.introduce(from);
            }
        }
        self.on_content(from, &out[..n], hops, maarse_crypto::ratchet::Format::Static);
        Some(Ok(result))
    }

    // ---------- sibling sync ----------

    /// We sent `msg` to `peer`: a copy for our other devices. The user is
    /// on this device.
    pub(super) fn person_sent(&mut self, peer: Address, msg: &[u8]) {
        self.persons.my_active = Some(Instant::now());
        self.sibling_copy(op::SIBLING_SENT, peer, msg);
    }

    /// We received `msg` from `peer` (a person or a device) through the
    /// contact's device `from`: a copy for our other devices, and a hint to
    /// write to the sibling the user is on.
    pub(super) fn person_received(&mut self, peer: Address, from: Address, msg: &[u8]) {
        self.sibling_copy(op::SIBLING_RECEIVED, peer, msg);
        self.redirect_hint(from);
    }

    /// The user sent from a sibling within the last hour, and later than
    /// from here: tell the contact's device to write there next time, so
    /// the message does not cross the network twice.
    fn redirect_hint(&mut self, contact_device: Address) {
        if self.persons.me.is_none() || self.persons.hinted.get(&contact_device).is_some_and(|t| t.elapsed() < Duration::from_secs(600)) {
            return;
        }
        let mine = self.persons.my_active;
        let Some((s, _)) = self
            .persons
            .sibling_active
            .iter()
            .filter(|(_, t)| t.elapsed() < Duration::from_secs(3600) && mine.is_none_or(|m| **t > m))
            .max_by_key(|(_, t)| **t)
            .map(|(a, t)| (*a, *t))
        else {
            return;
        };
        self.persons.hinted.insert(contact_device, Instant::now());
        let mut c = vec![content::PERSON, op::REDIRECT];
        c.extend_from_slice(&s.0);
        let _ = self.send_sealed(contact_device, &c, Pending::Control);
        self.log(format!("told {} to write to our device {} next time", short(&contact_device), short(&s)));
    }

    /// Sync now: our person's mail from the replicas, and copies of what the
    /// siblings have after the last sync.
    pub(super) fn person_sync(&mut self) {
        self.persons.last_fetch = None;
        let since = if self.persons.sync_since > 0 { self.persons.sync_since } else { unix_now().saturating_sub(7 * 86_400) };
        let siblings: Vec<Address> = self.persons.me.as_ref().map(|m| m.siblings(&self.addr).collect()).unwrap_or_default();
        for s in siblings {
            let mut c = vec![content::PERSON, op::SYNC_REQUEST];
            c.extend_from_slice(&since.to_le_bytes());
            let _ = self.send_sealed(s, &c, Pending::Control);
        }
    }

    /// A sibling asks for copies after `since`: about 6 (all of the last one's second), then where to go on.
    fn on_sync_request(&mut self, from: Address, since: u32) {
        const BATCH: usize = 6;
        let items: Vec<(u8, Address, u32, Vec<u8>)> = self
            .hist
            .store
            .as_ref()
            .map(|h| {
                h.since(since, BATCH)
                    .into_iter()
                    .map(|i| (if i.outgoing { op::SIBLING_OLD_SENT } else { op::SIBLING_OLD_RECEIVED }, i.conv, i.ts, i.content.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let next = items.last().map_or(since, |i| i.2);
        let more = items.len() >= BATCH;
        for (kind, peer, ts, msg) in &items {
            self.sibling_copy_to(from, *kind, *peer, *ts, msg);
        }
        let mut c = vec![content::PERSON, op::SYNC_DONE];
        c.extend_from_slice(&next.to_le_bytes());
        c.push(more as u8);
        let _ = self.send_sealed(from, &c, Pending::Control);
        if !items.is_empty() {
            self.log(format!("sync: {} copies to our device {}", items.len(), short(&from)));
        }
    }

    /// `a` is another device of our person (on our signed list, not revoked).
    pub(super) fn is_sibling(&self, a: &Address) -> bool {
        *a != self.addr && self.persons.me.as_ref().is_some_and(|m| m.list.contains(a))
    }

    /// The contact a file offered by our sibling `sender` was received from, if the sibling said so
    /// first (see [`op::SIBLING_FILE`]).
    pub(super) fn sibling_file_peer(&self, sender: &Address, file_id: u64) -> Option<Address> {
        if !self.is_sibling(sender) {
            return None;
        }
        self.persons.sibling_files.iter().find(|f| f.0 == file_id).map(|f| f.1)
    }

    /// We received a whole file from `peer`: our other devices get a copy, so it shows on every device
    /// of the person. Only to devices that can be reached over the internet; over LoRa a file copy would
    /// take the channel for something that is not urgent.
    pub(super) fn person_file_copy(&mut self, peer: Address, mime: &[u8], name: &[u8], data: &[u8]) {
        let Some(m) = &self.persons.me else { return };
        let siblings: Vec<Address> = m.siblings(&self.addr).collect();
        for s in siblings {
            if self.path_kind(&s) != super::PathKind::Tcp {
                self.log(format!("file copy to our device {} waits: not reachable over the internet", short(&s)));
                continue;
            }
            let (Ok(mime), Ok(name)) = (content::Small::from_slice(mime), content::Small::from_slice(name)) else { return };
            match self.send_file_bytes_noted(s, data.to_vec(), mime, name, Some(peer)) {
                Ok(_) => self.log(format!("copy of a file from {} on its way to our device {}", short(&peer), short(&s))),
                Err((_, e)) => self.log(format!("file copy to our device {} not sent: {e}", short(&s))),
            }
        }
    }

    fn sibling_copy(&mut self, kind: u8, peer: Address, msg: &[u8]) {
        let Some(m) = &self.persons.me else { return };
        let siblings: Vec<Address> = m.siblings(&self.addr).collect();
        if siblings.is_empty() {
            return;
        }
        let id = OsRng.next_u32();
        for s in siblings {
            self.sibling_copy_to(s, kind, peer, id, msg);
        }
    }

    /// One copy, in pieces if needed. For history copies `id` is the time.
    fn sibling_copy_to(&mut self, sibling: Address, kind: u8, peer: Address, id: u32, msg: &[u8]) {
        let pieces: Vec<&[u8]> = if msg.is_empty() { vec![&[][..]] } else { msg.chunks(PIECE).collect() };
        let count = pieces.len().min(15) as u8;
        for (i, piece) in pieces.iter().take(15).enumerate() {
            let mut c = vec![content::PERSON, op::SIBLING, kind];
            c.extend_from_slice(&peer.0);
            c.extend_from_slice(&id.to_le_bytes());
            c.push(((i as u8) << 4) | count);
            c.extend_from_slice(piece);
            // As a message: if the sibling is away it waits in a post office.
            let _ = self.send_sealed(sibling, &c, Pending::Message);
        }
    }

    // ---------- content from other devices ----------

    pub(super) fn on_person(&mut self, from: Address, o: u8, data: &[u8]) {
        match o {
            op::CERT => match DeviceCert::verify(&from, data) {
                Ok(c) => {
                    let new = !self.persons.certs.contains_key(&from);
                    let person = c.person();
                    self.persons.claims.entry(from).or_insert((person, Instant::now()));
                    self.persons.remember_cert(c);
                    if new {
                        self.log(format!("{} is a device of {}", short(&from), short(&person)));
                    }
                    if let Some(ip) = self.persons.early_inbox.remove(&from) {
                        self.note_inbox(person, ip);
                    }
                    self.tell_if_removed(from);
                    self.person_flush();
                    if self.mailbox.get(&person).is_some_and(|m| !m.is_empty()) {
                        self.flush_person_mail(person, Some(from));
                    }
                }
                Err(e) => self.log(format!("certificate from {} refused: {e:?}", short(&from))),
            },
            op::CERT_REQUEST => {
                self.persons.introduced.remove(&from);
                self.introduce(from);
            }
            op::INBOX_PUB => {
                let Some(ip) = InboxPublic::from_bytes(data) else { return };
                match self.persons.person_of(&from) {
                    Some(person) => self.note_inbox(person, ip),
                    None => {
                        self.persons.early_inbox.insert(from, ip);
                    }
                }
            }
            op::DEVICE_INBOX => self.on_device_inbox(from, data),
            op::INBOX_STATE => self.on_inbox_state(from, data),
            op::LINK_GRANT => {
                if !self.persons.awaiting.is_some_and(|t| Instant::now() < t) {
                    return self.log(format!("link from {} ignored: this device is not waiting to be linked", short(&from)));
                }
                match DeviceCert::verify(&self.addr, data) {
                    Ok(c) if self.persons.relink.as_ref().is_some_and(|r| r.person != c.person()) => {
                        self.log(format!("link from {} refused: we asked our own account, not this one", short(&from)));
                    }
                    Ok(c) => {
                        self.log(format!("{} offers to link us to {}", short(&from), short(&c.person())));
                        self.persons.granted = Some(c);
                        if let Some((sender, list)) = self.persons.early_list.take() {
                            self.on_list(sender, &list);
                        }
                    }
                    Err(e) => self.log(format!("link from {} refused: {e:?}", short(&from))),
                }
            }
            op::LIST => self.on_list(from, data),
            op::RELINK => self.on_relink(from, data),
            op::SIBLING => self.on_sibling(from, data),
            op::SIBLING_FILE if data.len() >= 24 => {
                if self.is_sibling(&from) {
                    if let Some(peer) = Address::from_slice(&data[..16]) {
                        let id = u64::from_le_bytes(data[16..24].try_into().unwrap_or_default());
                        let list = &mut self.persons.sibling_files;
                        list.retain(|f| f.2.elapsed() < Duration::from_secs(3600));
                        if list.len() >= 32 {
                            list.remove(0);
                        }
                        list.push((id, peer, Instant::now()));
                    }
                }
            }
            op::SYNC_REQUEST if data.len() >= 4 => {
                if self.persons.me.as_ref().is_some_and(|m| m.list.active().any(|a| a == from) && from != self.addr) {
                    self.on_sync_request(from, u32::from_le_bytes([data[0], data[1], data[2], data[3]]));
                }
            }
            op::SYNC_DONE if data.len() >= 5 => {
                if !self.persons.me.as_ref().is_some_and(|m| m.list.active().any(|a| a == from)) {
                    return;
                }
                let next = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
                if next > self.persons.sync_since {
                    self.persons.sync_since = next;
                    let _ = fs::write(self.persons.dir.join("person-sync.txt"), next.to_string());
                }
                if data[4] != 0 {
                    let mut c = vec![content::PERSON, op::SYNC_REQUEST];
                    c.extend_from_slice(&next.to_le_bytes());
                    let _ = self.send_sealed(from, &c, Pending::Control);
                }
            }
            op::REDIRECT if data.len() >= 16 => {
                // From a device of a person: its user is on another device.
                let (Some(person), Some(s)) = (self.persons.person_of(&from), Address::from_slice(&data[..16])) else { return };
                if s == from {
                    return;
                }
                self.persons.claims.insert(s, (person, Instant::now()));
                if self.persons.person_of(&s) != Some(person) {
                    self.ask_cert(s);
                }
                self.log(format!("{} says: write to {} for {} next time", short(&from), short(&s), short(&person)));
            }
            _ => {}
        }
    }

    fn note_inbox(&mut self, person: Address, ip: InboxPublic) {
        let newer = self.persons.inboxes.get(&person).is_none_or(|o| o.chain != ip.chain || ip.week >= o.week);
        if newer {
            self.persons.inboxes.insert(person, ip);
        }
    }

    /// The inbox chain from a sibling (when linked, or after a removal).
    fn on_inbox_state(&mut self, from: Address, data: &[u8]) {
        let Some(c) = data.get(..INBOX_STATE_LEN).and_then(InboxChain::from_bytes) else { return };
        let key: Option<[u8; 32]> = data.get(INBOX_STATE_LEN..).and_then(|k| k.try_into().ok());
        // While linking, the list may come after the chain.
        if self.persons.me.is_none() {
            if self.persons.granted.is_some() || self.persons.awaiting.is_some_and(|t| Instant::now() < t) {
                self.persons.granted_inbox = Some(c);
                self.persons.granted_inbox_from = Some(from);
                self.persons.granted_key = key;
            }
            return;
        }
        let me = self.addr;
        let Some(m) = self.persons.me.as_mut() else { return };
        if from == me || !m.list.active().any(|a| a == from) {
            return;
        }
        if m.inbox.as_ref().is_some_and(|o| o.chain == c.chain) && (key.is_none() || m.history_key == key) {
            return;
        }
        m.history_key = key.or(m.history_key);
        if m.inbox.as_ref().is_none_or(|o| o.chain != c.chain) {
            m.old_inbox = m.inbox.take();
            m.inbox = Some(c);
        }
        self.persons.save_member();
        self.persons.introduced.clear();
        self.log(format!("new inbox key from our device {}", short(&from)));
    }

    fn on_list(&mut self, from: Address, data: &[u8]) {
        // Our own person's list, or the one we are joining; or a contact's
        // list (it tells us which of their devices are removed).
        // The signature decides, not who brought it: our own person's key
        // first (a new master device after a restore is not known yet).
        let own = self.persons.me.as_ref().map(|m| m.cert.master).or(self.persons.granted.map(|g| g.master));
        let contact = self.persons.certs.get(&from).map(|c| c.master);
        let Some((master, list)) = [own, contact].into_iter().flatten().find_map(|k| DeviceList::verify(&k, data).ok().map(|l| (k, l))) else {
            let waiting = self.persons.me.is_none() && self.persons.granted.is_none() && self.persons.awaiting.is_some_and(|t| Instant::now() < t);
            if waiting && data.len() <= LIST_MAX_LEN {
                self.persons.early_list = Some((from, data.to_vec()));
                return self.log(format!("device list from {} kept until its link is here", short(&from)));
            }
            return self.log(format!("device list from {} refused (bad signature)", short(&from)));
        };
        let person = master.address();
        if self.persons.me.is_none() && let Some(g) = self.persons.granted {
            // An older list (the one that removed us, sent again over radio) can arrive after the
            // new grant: the grant is kept for the list that holds this device.
            if !list.contains(&self.addr) {
                return self.log("the device list does not hold this device");
            }
            self.persons.granted = None;
            self.persons.forget_relink();
            self.persons.awaiting = None;
            self.persons.early_list = None;
            let listed = self.persons.granted_inbox_from.take().is_some_and(|a| list.contains(&a));
            let inbox = self.persons.granted_inbox.take().filter(|_| listed);
            let history_key = self.persons.granted_key.take().filter(|_| listed);
            self.persons.me = Some(Member { master: None, cert: g, list: list.clone(), inbox, old_inbox: None, history_key });
            self.persons.lists.insert(person, list);
            self.persons.save_member();
            self.log(format!("linked to {} as device {}", short(&person), g.index));
            let words = link_words(&self.identity.public()).join(" ");
            self.broadcast(&Event::DeviceLinked { device: self.addr, index: g.index, words: heapless::Vec::from_slice(words.as_bytes()).unwrap_or_default() });
            self.person_changed();
            self.announce();
            return;
        }
        if !self.is_own_person(&person) {
            // A contact's list: keep the newest.
            if self.persons.lists.get(&person).is_none_or(|l| list.version > l.version) {
                self.persons.lists.insert(person, list);
            }
            return;
        }
        let Some(m) = self.persons.me.as_mut() else { return };
        if list.version <= m.list.version {
            return;
        }
        let removed = list.removes(&m.cert);
        if !removed && !list.contains(&self.addr) {
            return;
        }
        // Ask to be linked again: we may only have been linked after the
        // backup the account was restored from. The master's user decides.
        let relink = (removed && m.master.is_none()).then(|| Relink {
            person,
            cert: m.cert.to_bytes().to_vec(),
            ask: list.active().collect(),
            send_at: Some(Instant::now()),
            old: false,
        });
        m.list = list.clone();
        self.persons.lists.insert(person, list);
        if removed {
            self.log("this device was removed from the person");
            self.persons.me = None;
        }
        self.persons.save_member();
        if let Some(r) = relink {
            let mut b = r.cert.clone();
            b.extend(r.ask.iter().flat_map(|a| a.0));
            let _ = crate::private_file::write(&self.persons.dir.join(RELINK_FILE), &b, true);
            self.persons.relink = Some(r);
            self.persons.awaiting = Some(Instant::now() + RELINK_FOR);
        }
        self.person_changed();
        if removed {
            self.announce();
        }
    }

    /// Sends the request to be linked again to the devices still in the list.
    fn send_relink(&mut self) {
        let Some(r) = self.persons.relink.as_mut() else { return };
        r.send_at = r.old.then(|| Instant::now() + upgrade::ASK_EVERY);
        let mut b = vec![content::PERSON, op::RELINK];
        b.extend_from_slice(&r.cert);
        let ask = r.ask.clone();
        for d in ask {
            // As a message: the master device may be away.
            let _ = self.send_sealed(d, &b, Pending::Message);
        }
    }

    /// A removed device of our person asks to be linked again. Only the master
    /// device's user can say yes; nothing happens by itself.
    fn on_relink(&mut self, from: Address, data: &[u8]) {
        if data.len() == person_v1::CERT_LEN {
            return self.on_old_relink(from, data);
        }
        let Some(m) = &self.persons.me else { return };
        if m.master.is_none() || m.list.contains(&from) || self.persons.refused.contains(&from) {
            return;
        }
        if !DeviceCert::verify(&from, data).is_ok_and(|c| c.person() == m.person()) {
            return self.log(format!("link request from {} refused: not a device of our account", short(&from)));
        }
        if !self.persons.requests.contains(&from) {
            if self.persons.requests.len() >= MAX_DEVICES {
                return;
            }
            self.persons.requests.push(from);
        }
        self.log(format!("{} asks to be linked again", short(&from)));
        if let Some(ev) = self.relink_event(&from) {
            self.broadcast(&ev);
        }
    }

    /// A linked device of ours still holds its account in the old format. It is
    /// on our list, so it gets its new link without anyone being asked.
    fn on_old_relink(&mut self, from: Address, data: &[u8]) {
        let Some(m) = &self.persons.me else { return };
        let Some(master) = m.master.as_ref() else { return };
        let Some((public, index)) = person_v1::cert(&from, data) else { return };
        if public.address() != m.person() || !m.list.contains(&from) {
            return self.log(format!("link request from {} refused: not a device of our account", short(&from)));
        }
        let devices = m.list.devices.clone();
        let issued = unix_now().max(m.list.issued_until + 1);
        let cert = DeviceCert::issue(master, &from, index, issued);
        let Ok(list) = DeviceList::issue(master, next_version(m.list.version), issued, m.list.removals, &devices) else { return };
        self.send_link(cert, list);
        self.log(format!("linked {} again: its account was in the old format", short(&from)));
    }

    /// Takes a new certificate and list into use and sends them to the device.
    fn send_link(&mut self, cert: DeviceCert, list: DeviceList) {
        let Some(m) = self.persons.me.as_mut() else { return };
        let person = m.person();
        let inbox = m.inbox.clone();
        m.list = list.clone();
        self.persons.remember_cert(cert);
        self.persons.lists.insert(person, list.clone());
        self.persons.save_member();
        // To the new device: the grant, the inbox chain, then the list (to every device).
        let mut g = vec![content::PERSON, op::LINK_GRANT];
        g.extend_from_slice(&cert.to_bytes());
        // The certificate and the lists go as messages, like the inbox chain: one lost packet on the air
        // must not leave a device half linked, or not knowing that it was removed.
        let _ = self.send_sealed(cert.device, &g, Pending::Message);
        if let Some(c) = inbox {
            self.send_inbox_state(cert.device, &c);
        }
        self.send_list_to_all(&list);
    }

    fn relink_event(&self, device: &Address) -> Option<Event> {
        let words = link_words(self.known.get(device)?).join(" ");
        Some(Event::RelinkRequest { device: *device, words: heapless::Vec::from_slice(words.as_bytes()).unwrap_or_default() })
    }

    /// A device that shows a certificate of our person which the list has
    /// removed: it has not seen the list yet.
    fn tell_if_removed(&mut self, device: Address) {
        let Some(m) = &self.persons.me else { return };
        let Some(c) = self.persons.certs.get(&device) else { return };
        if c.person() != m.person() || !m.list.removes(c) {
            return;
        }
        let mut l = vec![content::PERSON, op::LIST];
        l.extend_from_slice(&m.list.to_bytes());
        let _ = self.send_sealed(device, &l, Pending::Control);
    }

    fn on_sibling(&mut self, from: Address, d: &[u8]) {
        let Some(m) = &self.persons.me else { return };
        if !m.list.contains(&from) || from == self.addr {
            if from != self.addr {
                self.ask_cert(from);
                self.tell_if_removed(from);
            }
            return self.log(format!("sibling copy from {} ignored: not one of our devices", short(&from)));
        }
        if d.len() < 1 + 16 + 4 + 1 {
            return;
        }
        let kind = d[0];
        let Some(peer) = Address::from_slice(&d[1..17]) else { return };
        let id = u32::from_le_bytes([d[17], d[18], d[19], d[20]]);
        let (i, count) = (d[21] >> 4, (d[21] & 0x0f).max(1));
        let piece = d[22..].to_vec();
        if kind == op::SIBLING_SENT {
            self.persons.sibling_active.insert(from, Instant::now());
        }
        if count == 1 {
            return self.sibling_done(from, kind, peer, id, piece);
        }
        let entry = self.persons.pieces.entry((from, id)).or_insert_with(|| (kind, count, peer, vec![None; count as usize]));
        if let Some(slot) = entry.3.get_mut(i as usize) {
            *slot = Some(piece);
        }
        if entry.3.iter().any(Option::is_none) {
            return;
        }
        let (kind, _, peer, parts) = self.persons.pieces.remove(&(from, id)).unwrap_or_default();
        let msg: Vec<u8> = parts.into_iter().flatten().flatten().collect();
        self.sibling_done(from, kind, peer, id, msg);
    }

    /// `true` if this live copy was already handled: the same copy id from the same device, or the same
    /// text from the same peer within two minutes (a resend under a new id).
    fn sibling_seen(&mut self, from: Address, peer: Address, id: u32, msg: &[u8]) -> bool {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        msg.hash(&mut hasher);
        let digest = hasher.finish();
        let list = &mut self.persons.seen_siblings;
        list.retain(|s| s.4.elapsed() < Duration::from_secs(3600));
        if list.iter().any(|s| (s.0 == from && s.1 == id) || (s.0 == from && s.2 == peer && s.3 == digest && s.4.elapsed() < Duration::from_secs(120))) {
            return true;
        }
        if list.len() >= 512 {
            list.remove(0);
        }
        list.push((from, id, peer, digest, Instant::now()));
        false
    }

    fn sibling_done(&mut self, from: Address, kind: u8, peer: Address, id: u32, msg: Vec<u8>) {
        if matches!(kind, op::SIBLING_RECEIVED | op::SIBLING_SENT) && self.sibling_seen(from, peer, id, &msg) {
            return self.log(format!("copy from our device {} was already shown: ignored", short(&from)));
        }
        match kind {
            op::SIBLING_RECEIVED => {
                self.log(format!("copy from our device {}: message from {}", short(&from), short(&peer)));
                self.broadcast(&Event::DirectReceived { from: peer, hops: 0, text: text(&msg) });
            }
            op::SIBLING_SENT => {
                self.log(format!("copy from our device {}: message to {}", short(&from), short(&peer)));
                self.hist_sent(0, crate::history::KIND_DIRECT, peer, 0, &msg);
            }
            // From a sync: into the history at its own time, without a
            // notification, unless we have it already.
            op::SIBLING_OLD_RECEIVED | op::SIBLING_OLD_SENT => {
                self.hist_import(peer, kind == op::SIBLING_OLD_SENT, id, &msg);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
impl Node {
    /// Makes this node a linked device that has `sibling` as its other device (for tests in node.rs).
    pub(super) fn link_with_sibling_for_test(&mut self, sibling: Address) {
        let master = Identity::from_secret_bytes(&[1; 64]);
        let list = DeviceList::issue(&master, 1, 100, false, &[self.addr, sibling]).unwrap();
        let cert = DeviceCert::issue(&master, &self.addr, 0, 100);
        self.persons.me = Some(Member { master: None, cert, list, inbox: None, old_inbox: None, history_key: None });
    }

    /// Makes this node a linked device holding `inbox` (for tests in node.rs).
    pub(super) fn link_for_test(&mut self, inbox: InboxChain) {
        let master = Identity::from_secret_bytes(&[1; 64]);
        let list = DeviceList::issue(&master, 1, 100, false, &[self.addr]).unwrap();
        let cert = DeviceCert::issue(&master, &self.addr, 0, 100);
        self.persons.me = Some(Member { master: None, cert, list, inbox: Some(inbox), old_inbox: None, history_key: None });
    }
}

#[cfg(test)]
mod person_of_tests {
    use super::*;

    fn identity(seed: u8) -> Identity {
        Identity::from_secret_bytes(&[seed; 64])
    }

    fn persons_with(me_device: Address, list: DeviceList, master: &Identity) -> Persons {
        let dir = std::env::temp_dir().join(format!("maarse-person-of-{}", me_device.0[0]));
        let _ = fs::create_dir_all(&dir);
        let mut p = Persons::load(&dir, &me_device);
        p.me = Some(Member { master: None, cert: DeviceCert::issue(master, &me_device, 2, 100), list, inbox: None, old_inbox: None, history_key: None });
        p
    }

    #[test]
    fn own_devices_map_to_the_person_without_certificates_and_nobody_else_does() {
        let master = identity(1);
        let (pc, phone, old_pc, stranger) = (Address([10; 16]), Address([11; 16]), Address([12; 16]), Address([13; 16]));
        let list = DeviceList::issue(&master, 3, 100, true, &[phone, pc]).unwrap();
        let mut p = persons_with(pc, list, &master);
        let person = master.public().address();

        // The phone is on our signed list: shown as us, no certificate needed.
        assert_eq!(p.person_of(&phone), Some(person));
        // A removed device and a device that is not listed are not us.
        p.certs.insert(old_pc, DeviceCert::issue(&master, &old_pc, 1, 100));
        assert_eq!(p.person_of(&old_pc), None);
        assert_eq!(p.person_of(&stranger), None);

        // Claiming to be us in an announce is not enough.
        p.claims.insert(stranger, (person, Instant::now()));
        assert_eq!(p.person_of(&stranger), None);

        // A certificate from another master maps to that master's person, never to ours.
        let other = identity(2);
        let c = DeviceCert::issue(&other, &stranger, 0, 100);
        p.certs.insert(stranger, c);
        assert_eq!(p.person_of(&stranger), Some(other.public().address()));
        assert_ne!(p.person_of(&stranger), Some(person));
    }
}

#[cfg(test)]
mod order_tests {
    use super::*;

    /// Over radio the list and the inbox key can arrive before the certificate they belong to.
    #[test]
    fn a_link_whose_messages_overtake_one_another_still_links() {
        let dir = std::env::temp_dir().join(format!("maarse-link-order-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut node = Node::new(&super::super::file_interop_tests::cfg(dir.clone())).unwrap();
        let master = Identity::generate(&mut rand_core::OsRng);
        let pc = master.address();
        let devices = [pc, node.addr];
        let list = DeviceList::issue(&master, 1, 1000, false, &devices).unwrap();
        let cert = DeviceCert::issue(&master, &node.addr, 1, 1000);
        node.persons.awaiting = Some(Instant::now() + AWAIT_FOR);

        node.on_person(pc, op::LIST, &list.to_bytes());
        assert!(node.persons.me.is_none(), "nothing to check the list against yet");
        node.on_person(pc, op::LINK_GRANT, &cert.to_bytes());

        let m = node.persons.me.as_ref().expect("linked");
        assert_eq!(m.person(), master.address());
        assert_eq!(m.list.devices.as_slice(), &devices);
        let _ = fs::remove_dir_all(&dir);
    }

    /// Linked again after a removal: the removal list may be sent again and arrive after the new grant.
    #[test]
    fn a_late_removal_list_does_not_use_up_a_new_grant() {
        let dir = std::env::temp_dir().join(format!("maarse-link-late-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut node = Node::new(&super::super::file_interop_tests::cfg(dir.clone())).unwrap();
        let master = Identity::generate(&mut rand_core::OsRng);
        let pc = master.address();
        let removal = DeviceList::issue(&master, 2, 1000, true, &[pc]).unwrap();
        let list = DeviceList::issue(&master, 3, 1001, true, &[pc, node.addr]).unwrap();
        let cert = DeviceCert::issue(&master, &node.addr, 1, 1001);
        node.persons.awaiting = Some(Instant::now() + AWAIT_FOR);

        node.on_person(pc, op::LINK_GRANT, &cert.to_bytes());
        node.on_person(pc, op::LIST, &removal.to_bytes());
        node.on_person(pc, op::LIST, &list.to_bytes());

        assert!(node.persons.me.as_ref().is_some_and(|m| m.list.contains(&node.addr)), "linked");
        let _ = fs::remove_dir_all(&dir);
    }
}
