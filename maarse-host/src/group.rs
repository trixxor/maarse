//! Private groups with members: the rules, without I/O.
//!
//! **Only the owner** makes keys and member lists. Everyone else takes a key
//! or a removal from the owner and from nobody else, so no member can throw
//! out, lock out or let back in another. A group whose owner is gone keeps
//! working, but nobody can be added or removed (there is no takeover).
//!
//! Control messages travel as direct messages, which prove their sender.

use maarse_core::Address;
use rand_core::CryptoRngCore;
use serde::{Deserialize, Serialize};

pub const HEADER: u8 = 1;
pub const JOIN: u8 = 2;
pub const NO: u8 = 3;
pub const LEAVE: u8 = 4;

pub const MAX_MEMBERS: usize = 50;
pub const MAX_GROUPS: usize = 20;
pub const MAX_NAME: usize = 24;
const MAX_REQUESTS: usize = 20;

pub type Id = [u8; 16];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    /// We have asked to join and wait for the key.
    Waiting,
    In,
    /// Refused or removed: no key any more.
    Out,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Group {
    pub id: Id,
    pub state: State,
    pub name: String,
    pub owner: [u8; 16],
    /// Goes up with every member let in or taken out. Never goes down.
    pub version: u32,
    pub key: [u8; 32],
    /// The key before the latest change, kept by the owner to notice a member
    /// who has not got the new one.
    pub old_key: Option<[u8; 32]>,
    /// The owner only: everyone in the group, the owner too.
    pub members: Vec<[u8; 16]>,
    /// Asking to be let in (the owner only).
    pub requests: Vec<[u8; 16]>,
}

// ---------- messages on the group's channel ----------
//
// What a channel packet of a group holds after the sender's address:
//
//   TEXT        1 | time | text
//   TEXT_PROOF  2 | time | n | n ids | signature (64) | text
//   PROOF       3 | n | n ids | signature (64)
//
// `time` is when it was written (Unix seconds, little endian). It is part of
// the message id, so a signature covers it and an old packet sent again is
// known for what it is.
//
// The channel encryption does not prove the sender: any member can write in
// another's name. A proof is the sender's signature over message ids. It is
// not on every message, which would cost too much airtime.

const LINE_TEXT: u8 = 1;
const LINE_TEXT_PROOF: u8 = 2;
const LINE_PROOF: u8 = 3;

/// A proof goes with every message of this many, over radio.
pub const PROVE_EVERY: usize = 5;
/// A message this long after the sender's last one is signed at once: one
/// packet instead of a message and a proof later.
pub const PROVE_DIRECT_AFTER_S: u64 = 120;
/// The longest a message waits for its proof once the sender is quiet.
pub const PROVE_AFTER_QUIET_S: u64 = 600;
/// Older messages are refused (post offices keep 30 days), and ones from
/// further in the future than clocks differ.
pub const MAX_AGE_S: u64 = 31 * 24 * 3600;
pub const MAX_AHEAD_S: u64 = 24 * 3600;

pub type MsgId = [u8; 8];

/// The id of a message: what it says, when, who it says wrote it and its nonce.
pub fn msg_id(group: &Id, sender: &Address, nonce: &[u8], time: u32, text: &[u8]) -> MsgId {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(group);
    h.update(sender.0);
    h.update(nonce);
    h.update(time.to_le_bytes());
    h.update(text);
    let mut id = [0; 8];
    id.copy_from_slice(&h.finalize()[..8]);
    id
}

/// The bytes a proof signs.
pub fn proof_data(group: &Id, sender: &Address, ids: &[MsgId]) -> Vec<u8> {
    let mut d = group.to_vec();
    d.extend_from_slice(&sender.0);
    d.extend(ids.iter().flatten());
    d
}

pub struct Proof {
    /// The ids named in the packet (without the id of its own text).
    pub earlier: Vec<MsgId>,
    pub signature: [u8; 64],
}

pub fn text_line(time: u32, text: &[u8]) -> Vec<u8> {
    let mut b = vec![LINE_TEXT];
    b.extend_from_slice(&time.to_le_bytes());
    b.extend_from_slice(text);
    b
}

/// A proof, with the time and text it goes with, or alone.
pub fn proof_line(proof: &Proof, text: Option<(u32, &[u8])>) -> Vec<u8> {
    let mut b = vec![if text.is_some() { LINE_TEXT_PROOF } else { LINE_PROOF }];
    if let Some((time, _)) = text {
        b.extend_from_slice(&time.to_le_bytes());
    }
    b.push(proof.earlier.len() as u8);
    b.extend(proof.earlier.iter().flatten());
    b.extend_from_slice(&proof.signature);
    if let Some((_, text)) = text {
        b.extend_from_slice(text);
    }
    b
}

/// Time and text of a message.
pub type Text<'a> = (u32, &'a [u8]);

/// The text and the proof in a channel message, either of which may be missing.
pub fn parse_line(b: &[u8]) -> Option<(Option<Text<'_>>, Option<Proof>)> {
    let (&kind, mut rest) = b.split_first()?;
    let mut time = 0;
    if kind == LINE_TEXT || kind == LINE_TEXT_PROOF {
        time = u32::from_le_bytes(rest.get(..4)?.try_into().ok()?);
        rest = &rest[4..];
    }
    if kind == LINE_TEXT {
        return Some((Some((time, rest)), None));
    }
    if kind != LINE_TEXT_PROOF && kind != LINE_PROOF {
        return None;
    }
    let (&n, rest) = rest.split_first()?;
    let n = n as usize;
    if n > PROVE_EVERY || rest.len() < n * 8 + 64 {
        return None;
    }
    let earlier = rest[..n * 8].chunks_exact(8).filter_map(|c| c.try_into().ok()).collect();
    let signature = rest[n * 8..n * 8 + 64].try_into().ok()?;
    let text = &rest[n * 8 + 64..];
    Some(((kind == LINE_TEXT_PROOF).then_some((time, text)), Some(Proof { earlier, signature })))
}

/// A message to send.
#[derive(Debug, PartialEq, Eq)]
pub struct Out {
    pub to: Address,
    pub body: Vec<u8>,
}

/// What a command or a message led to.
#[derive(Debug, Default)]
pub struct Done {
    pub send: Vec<Out>,
    /// Groups whose state, key or members changed.
    pub changed: Vec<Id>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    NotAllowed,
    Unknown,
    Full,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Groups {
    pub list: Vec<Group>,
}

impl Group {
    pub fn is_owner(&self, a: &Address) -> bool {
        self.owner == a.0
    }

    fn header(&self) -> Vec<u8> {
        let mut b = vec![HEADER];
        b.extend_from_slice(&self.id);
        b.extend_from_slice(&self.version.to_le_bytes());
        b.extend_from_slice(&self.key);
        b.extend_from_slice(self.name.as_bytes());
        b
    }

    /// "Not in the group", as of this version.
    fn no(&self) -> Vec<u8> {
        let mut b = vec![NO];
        b.extend_from_slice(&self.id);
        b.extend_from_slice(&self.version.to_le_bytes());
        b
    }

    fn forget_secrets(&mut self) {
        self.key = [0; 32];
        self.old_key = None;
        self.members.clear();
        self.requests.clear();
    }
}

fn clean_name(name: &str) -> String {
    let mut s = String::new();
    for c in name.trim().chars().filter(|c| !c.is_control()) {
        if s.len() + c.len_utf8() > MAX_NAME {
            break;
        }
        s.push(c);
    }
    if s.is_empty() { "group".into() } else { s }
}

impl Groups {
    pub fn get(&self, id: &Id) -> Option<&Group> {
        self.list.iter().find(|g| g.id == *id)
    }

    fn at(&mut self, id: &Id) -> Result<&mut Group, Refused> {
        self.list.iter_mut().find(|g| g.id == *id).ok_or(Refused::Unknown)
    }

    /// A group of which `me` is the owner.
    fn owned(&mut self, id: &Id, me: &Address) -> Result<&mut Group, Refused> {
        let g = self.at(id)?;
        if g.state != State::In || !g.is_owner(me) {
            return Err(Refused::NotAllowed);
        }
        Ok(g)
    }

    pub fn create(&mut self, me: Address, name: &str, rng: &mut impl CryptoRngCore) -> Result<Done, Refused> {
        if self.list.len() >= MAX_GROUPS {
            return Err(Refused::Full);
        }
        let (mut id, mut key) = ([0; 16], [0; 32]);
        rng.fill_bytes(&mut id);
        rng.fill_bytes(&mut key);
        self.list.push(Group {
            id,
            state: State::In,
            name: clean_name(name),
            owner: me.0,
            version: 1,
            key,
            old_key: None,
            members: vec![me.0],
            requests: Vec::new(),
        });
        Ok(Done { send: Vec::new(), changed: vec![id] })
    }

    /// Asks `owner`, named in the invitation, to be let into the group `id`.
    pub fn ask(&mut self, me: Address, id: Id, owner: Address, name: &str) -> Result<Done, Refused> {
        if owner == me {
            return Err(Refused::NotAllowed);
        }
        // What we knew of the group's version is kept: nothing older counts.
        let mut version = 0;
        match self.list.iter().position(|g| g.id == id) {
            Some(i) if self.list[i].state == State::In => return Ok(Done { send: Vec::new(), changed: vec![id] }),
            Some(i) => {
                let old = self.list.remove(i);
                if old.owner == owner.0 {
                    version = old.version;
                }
            }
            None if self.list.len() >= MAX_GROUPS => return Err(Refused::Full),
            None => {}
        }
        self.list.push(Group {
            id,
            state: State::Waiting,
            name: clean_name(name),
            owner: owner.0,
            version,
            key: [0; 32],
            old_key: None,
            members: Vec::new(),
            requests: Vec::new(),
        });
        let mut body = vec![JOIN];
        body.extend_from_slice(&id);
        Ok(Done { send: vec![Out { to: owner, body }], changed: vec![id] })
    }

    pub fn let_in(&mut self, me: Address, id: Id, who: Address) -> Result<Done, Refused> {
        let g = self.owned(&id, &me)?;
        if !g.members.contains(&who.0) {
            if g.members.len() >= MAX_MEMBERS {
                return Err(Refused::Full);
            }
            g.members.push(who.0);
            // Above any removal notice they have had.
            g.version = g.version.saturating_add(1);
        }
        g.requests.retain(|r| *r != who.0);
        Ok(Done { send: vec![Out { to: who, body: g.header() }], changed: vec![id] })
    }

    pub fn refuse(&mut self, me: Address, id: Id, who: Address) -> Result<Done, Refused> {
        let g = self.owned(&id, &me)?;
        g.requests.retain(|r| *r != who.0);
        Ok(Done { send: vec![Out { to: who, body: g.no() }], changed: vec![id] })
    }

    /// Takes `who` out: a new key to everyone who stays.
    pub fn remove(&mut self, me: Address, id: Id, who: Address, rng: &mut impl CryptoRngCore) -> Result<Done, Refused> {
        let g = self.owned(&id, &me)?;
        if who == me {
            return Err(Refused::NotAllowed);
        }
        if !g.members.contains(&who.0) {
            return Err(Refused::Unknown);
        }
        g.members.retain(|m| *m != who.0);
        g.version = g.version.saturating_add(1);
        g.old_key = Some(g.key);
        rng.fill_bytes(&mut g.key);
        let header = g.header();
        let mut send: Vec<Out> = g.members.iter().filter(|m| **m != me.0).map(|m| Out { to: Address(*m), body: header.clone() }).collect();
        send.push(Out { to: who, body: g.no() });
        Ok(Done { send, changed: vec![id] })
    }

    /// Leaves the group and forgets it. The owner cannot while others are in
    /// it: the group would have nobody to manage it.
    pub fn leave(&mut self, me: Address, id: Id) -> Result<Done, Refused> {
        let g = self.at(&id)?;
        if g.state == State::In && g.is_owner(&me) && g.members.len() > 1 {
            return Err(Refused::NotAllowed);
        }
        let mut done = Done { send: Vec::new(), changed: vec![id] };
        if g.state == State::In && !g.is_owner(&me) {
            let mut body = vec![LEAVE];
            body.extend_from_slice(&id);
            done.send.push(Out { to: Address(g.owner), body });
        }
        self.list.retain(|g| g.id != id);
        Ok(done)
    }

    /// A member wrote on the key before the latest change: send it the new one.
    pub fn old_key_used(&self, me: Address, id: &Id, by: Address) -> Option<Out> {
        let g = self.get(id)?;
        (g.state == State::In && g.is_owner(&me) && by != me && g.members.contains(&by.0))
            .then(|| Out { to: by, body: g.header() })
    }

    /// A group message from `from`, proven by the encryption.
    pub fn received(&mut self, me: Address, from: Address, body: &[u8], rng: &mut impl CryptoRngCore) -> Done {
        let Some((&op, rest)) = body.split_first() else { return Done::default() };
        let Some(id) = rest.get(..16).and_then(|b| Id::try_from(b).ok()) else { return Done::default() };
        let rest = &rest[16..];
        match op {
            HEADER => self.on_header(from, id, rest),
            JOIN => self.on_join(me, from, id),
            NO => self.on_no(from, id, rest),
            LEAVE => match self.owned(&id, &me) {
                Ok(g) if !g.is_owner(&from) => self.remove(me, id, from, rng).map(without_no).unwrap_or_default(),
                _ => Done::default(),
            },
            _ => Done::default(),
        }
    }

    fn on_header(&mut self, from: Address, id: Id, b: &[u8]) -> Done {
        let none = Done::default();
        if b.len() < 4 + 32 {
            return none;
        }
        let version = u32::from_le_bytes(b[..4].try_into().unwrap_or_default());
        let key: [u8; 32] = b[4..36].try_into().unwrap_or_default();
        let name = clean_name(&String::from_utf8_lossy(&b[36..]));
        // Only a group we are in or asked for, and only from its owner.
        let Ok(g) = self.at(&id) else { return none };
        if !g.is_owner(&from) || version <= g.version {
            return none;
        }
        if g.state == State::In && g.key != key {
            g.old_key = None;
        }
        (g.state, g.version, g.key, g.name) = (State::In, version, key, name);
        Done { send: Vec::new(), changed: vec![id] }
    }

    fn on_join(&mut self, me: Address, from: Address, id: Id) -> Done {
        let Ok(g) = self.owned(&id, &me) else { return Done::default() };
        // Already in: the key was lost on the way, send it again.
        if g.members.contains(&from.0) {
            // A higher number, or one who forgot the group would ignore it.
            g.version = g.version.saturating_add(1);
            return Done { send: vec![Out { to: from, body: g.header() }], changed: vec![id] };
        }
        if g.requests.contains(&from.0) || g.requests.len() >= MAX_REQUESTS {
            return Done::default();
        }
        g.requests.push(from.0);
        Done { send: Vec::new(), changed: vec![id] }
    }

    fn on_no(&mut self, from: Address, id: Id, b: &[u8]) -> Done {
        let Some(version) = b.get(..4).and_then(|v| v.try_into().ok()).map(u32::from_le_bytes) else { return Done::default() };
        let Ok(g) = self.at(&id) else { return Done::default() };
        if !g.is_owner(&from) || version <= g.version {
            return Done::default();
        }
        (g.state, g.version) = (State::Out, version);
        g.forget_secrets();
        Done { send: Vec::new(), changed: vec![id] }
    }
}

/// Who left by itself is not told that it is out.
fn without_no(mut done: Done) -> Done {
    done.send.retain(|o| o.body.first() != Some(&NO));
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand_core::OsRng;

    /// Nodes that hand each other's messages on at once.
    struct Net(Vec<Groups>);

    fn at(i: usize) -> Address {
        Address([i as u8 + 1; 16])
    }

    impl Net {
        fn new(n: usize) -> Self {
            Net((0..n).map(|_| Groups::default()).collect())
        }

        fn run(&mut self, from: usize, done: Done) {
            let mut queue: std::collections::VecDeque<(usize, Out)> = done.send.into_iter().map(|o| (from, o)).collect();
            while let Some((from, o)) = queue.pop_front() {
                // The content type byte goes in front (ratchet::MAX_FS_TEXT).
                assert!(o.body.len() < maarse_crypto::ratchet::MAX_FS_TEXT, "{} bytes do not fit a direct message", o.body.len());
                let to = (o.to.0[0] - 1) as usize;
                let done = self.0[to].received(o.to, at(from), &o.body, &mut OsRng);
                queue.extend(done.send.into_iter().map(|o| (to, o)));
            }
        }

        /// Node 0 makes a group and lets `members` in.
        fn group(&mut self, members: &[usize]) -> Id {
            let done = self.0[0].create(at(0), "Boat club", &mut OsRng).unwrap();
            let id = done.changed[0];
            for &m in members {
                let done = self.0[m].ask(at(m), id, at(0), "Boat club").unwrap();
                self.run(m, done);
                let done = self.0[0].let_in(at(0), id, at(m)).unwrap();
                self.run(0, done);
            }
            id
        }

        fn key(&self, i: usize, id: &Id) -> Option<[u8; 32]> {
            self.0[i].get(id).filter(|g| g.state == State::In).map(|g| g.key)
        }
    }

    #[test]
    fn a_newcomer_waits_until_let_in() {
        let mut net = Net::new(2);
        let id = net.group(&[]);
        let done = net.0[1].ask(at(1), id, at(0), "Boat club").unwrap();
        net.run(1, done);
        assert_eq!(net.0[1].get(&id).unwrap().state, State::Waiting);
        assert_eq!(net.0[0].get(&id).unwrap().requests, [at(1).0]);
        let done = net.0[0].let_in(at(0), id, at(1)).unwrap();
        net.run(0, done);
        assert_eq!(net.key(1, &id), net.key(0, &id));
        assert!(net.0[0].get(&id).unwrap().requests.is_empty());
    }

    #[test]
    fn a_removed_member_does_not_get_the_new_key() {
        let mut net = Net::new(4);
        let id = net.group(&[1, 2, 3]);
        let before = net.key(0, &id);
        let done = net.0[0].remove(at(0), id, at(2), &mut OsRng).unwrap();
        net.run(0, done);
        assert_ne!(net.key(0, &id), before);
        assert_eq!(net.key(1, &id), net.key(0, &id));
        assert_eq!(net.key(3, &id), net.key(0, &id));
        assert_eq!(net.0[2].get(&id).unwrap().state, State::Out);
        assert_eq!(net.0[2].get(&id).unwrap().key, [0; 32]);
    }

    #[test]
    fn only_the_owner_changes_anything() {
        let mut net = Net::new(4);
        let id = net.group(&[1, 2]);
        let key = net.key(1, &id);
        // Members cannot let in, remove or refuse.
        assert_eq!(net.0[1].let_in(at(1), id, at(3)).unwrap_err(), Refused::NotAllowed);
        assert_eq!(net.0[1].remove(at(1), id, at(2), &mut OsRng).unwrap_err(), Refused::NotAllowed);
        // Nor by making the messages themselves: a newer key, or a removal.
        let mut forged = net.0[1].get(&id).unwrap().header();
        forged[17..21].copy_from_slice(&99u32.to_le_bytes());
        forged[21] ^= 1;
        let mut no = net.0[1].get(&id).unwrap().no();
        no[17..21].copy_from_slice(&99u32.to_le_bytes());
        for target in [0, 1] {
            for body in [&forged, &no] {
                let done = net.0[target].received(at(target), at(2), body, &mut OsRng);
                assert!(done.changed.is_empty() && done.send.is_empty());
            }
        }
        assert_eq!(net.key(1, &id), key);
        assert_eq!(net.key(0, &id), key);
    }

    #[test]
    fn old_news_does_not_undo_newer() {
        let mut net = Net::new(3);
        let id = net.group(&[1]);
        let done = net.0[2].ask(at(2), id, at(0), "Boat club").unwrap();
        net.run(2, done);
        let early = net.0[0].let_in(at(0), id, at(2)).unwrap();
        let early_header = early.send[0].body.clone();
        net.run(0, early);
        let done = net.0[0].remove(at(0), id, at(2), &mut OsRng).unwrap();
        let notice = done.send.iter().find(|o| o.to == at(2)).unwrap().body.clone();
        net.run(0, done);
        // The key from before the removal arrives late: still out.
        net.0[2].received(at(2), at(0), &early_header, &mut OsRng);
        assert_eq!(net.0[2].get(&id).unwrap().state, State::Out);
        // Let in again: the late removal notice no longer counts.
        let done = net.0[2].ask(at(2), id, at(0), "Boat club").unwrap();
        net.run(2, done);
        let done = net.0[0].let_in(at(0), id, at(2)).unwrap();
        net.run(0, done);
        net.0[2].received(at(2), at(0), &notice, &mut OsRng);
        assert_eq!(net.key(2, &id), net.key(0, &id));
    }

    #[test]
    fn nobody_is_put_into_a_group_it_did_not_ask_for() {
        let mut net = Net::new(2);
        let id = net.group(&[]);
        let header = net.0[0].get(&id).unwrap().header();
        net.0[1].received(at(1), at(0), &header, &mut OsRng);
        assert!(net.0[1].get(&id).is_none());
    }

    #[test]
    fn a_first_header_must_come_from_the_owner_in_the_invitation() {
        let mut net = Net::new(3);
        let id = net.group(&[]);
        // Node 2 asked node 0; node 1 answers instead.
        let done = net.0[2].ask(at(2), id, at(0), "Boat club").unwrap();
        net.run(2, done);
        let mut fake = net.0[0].get(&id).unwrap().header();
        fake[21] ^= 1;
        net.0[2].received(at(2), at(1), &fake, &mut OsRng);
        assert_eq!(net.0[2].get(&id).unwrap().state, State::Waiting);
    }

    #[test]
    fn a_member_who_leaves_takes_no_key_along() {
        let mut net = Net::new(3);
        let id = net.group(&[1, 2]);
        let before = net.key(0, &id);
        let done = net.0[1].leave(at(1), id).unwrap();
        net.run(1, done);
        assert!(net.0[1].get(&id).is_none());
        assert_ne!(net.key(0, &id), before);
        assert_eq!(net.key(2, &id), net.key(0, &id));
        assert_eq!(net.0[0].get(&id).unwrap().members.len(), 2);
        assert_eq!(net.0[0].leave(at(0), id).unwrap_err(), Refused::NotAllowed);
    }

    #[test]
    fn a_member_on_the_old_key_is_sent_the_new_one() {
        let mut net = Net::new(3);
        let id = net.group(&[1, 2]);
        // Node 1 misses the change.
        let done = net.0[0].remove(at(0), id, at(2), &mut OsRng).unwrap();
        assert_ne!(net.key(0, &id), net.key(1, &id));
        drop(done);
        let out = net.0[0].old_key_used(at(0), &id, at(1)).unwrap();
        net.run(0, Done { send: vec![out], changed: Vec::new() });
        assert_eq!(net.key(1, &id), net.key(0, &id));
        assert!(net.0[0].old_key_used(at(0), &id, at(2)).is_none(), "not to the removed one");
    }

    #[test]
    fn channel_lines_are_read_back() {
        let proof = Proof { earlier: vec![[1; 8], [2; 8]], signature: [9; 64] };
        let line = proof_line(&proof, Some((77, b"hi")));
        let (text, got) = parse_line(&line).unwrap();
        let got = got.unwrap();
        assert_eq!((text, got.earlier, got.signature), (Some((77, &b"hi"[..])), proof.earlier.clone(), proof.signature));
        assert!(matches!(parse_line(&proof_line(&proof, None)), Some((None, Some(_)))));
        assert!(matches!(parse_line(&text_line(5, b"x")), Some((Some((5, b"x")), None))));
        assert!(parse_line(&line[..20]).is_none());
        assert!(parse_line(&[1, 2]).is_none());
        assert!(parse_line(b"").is_none());
    }

    #[test]
    fn an_id_is_bound_to_group_sender_time_and_text() {
        let id = msg_id(&[1; 16], &at(0), &[7; 8], 5, b"yes");
        assert_ne!(id, msg_id(&[2; 16], &at(0), &[7; 8], 5, b"yes"));
        assert_ne!(id, msg_id(&[1; 16], &at(1), &[7; 8], 5, b"yes"));
        assert_ne!(id, msg_id(&[1; 16], &at(0), &[7; 8], 6, b"yes"));
        assert_ne!(id, msg_id(&[1; 16], &at(0), &[7; 8], 5, b"no"));
    }

    #[test]
    fn fifty_members_fit() {
        let mut net = Net::new(50);
        let id = net.group(&(1..50).collect::<Vec<_>>());
        let done = net.0[0].remove(at(0), id, at(49), &mut OsRng).unwrap();
        assert_eq!(done.send.len(), 49);
        net.run(0, done);
        assert_eq!(net.key(48, &id), net.key(0, &id));
    }
}
