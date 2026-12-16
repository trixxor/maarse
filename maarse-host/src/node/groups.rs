//! The node's side of private groups with members: keeps them on disk, sends
//! their control messages until they are acknowledged, and carries their
//! channel messages. The rules are in [`crate::group`].
//!
//! Clients know a group by its id, which never changes. The channel address
//! follows the key and is only used on the air.

use super::*;
use crate::group::{self, Done, Groups, Id, MsgId, Out, Proof, State};
use crate::group_store;
use maarse_crypto::{group_address, group_public, sign_group_request, verify_group_request};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};

const FILE: &str = "groups.json";
/// Waits between the tries of a message that was not acknowledged.
const RETRY: [u64; 5] = [60, 300, 900, 3600, 14_400];
const GIVE_UP: u64 = 7 * 24 * 3600;
/// Received messages remembered for proofs that come later (and the other way).
const REMEMBER: usize = 500;
/// Proofs from senders whose keys we have not heard yet.
const MAX_UNCHECKED: usize = 20;
/// Message ids remembered per group, so that nothing is shown twice.
const HAD: usize = 500;
const HAD_FILE: &str = "groups-seen.json";
/// A member on the old key is sent the new one at most this often.
const OLD_KEY_EVERY: Duration = Duration::from_secs(3600);
/// Group messages waiting for a post office to take them.
const MAX_TO_STORE: usize = 50;
/// How often the groups' history is asked for, and the soonest again.
const FETCH_EVERY: Duration = Duration::from_secs(600);
const FETCH_SOONEST: Duration = Duration::from_secs(20);
/// A post office's clock may differ this much from ours.
const CLOCK_SLACK_MS: u64 = 300_000;
/// Answers read from one post office in one round.
const MAX_PAGES: usize = 10;

/// A message of another member in a group.
type Seen = (Id, Address, MsgId);

/// What of ours has not been proven to the group yet.
struct Unsigned {
    ids: Vec<MsgId>,
    last: Instant,
}

mod op {
    pub const LIST: u8 = 0;
    pub const CREATE: u8 = 1;
    pub const ASK: u8 = 2;
    pub const LET_IN: u8 = 3;
    pub const REFUSE: u8 = 4;
    pub const REMOVE: u8 = 5;
    pub const LEAVE: u8 = 8;
}

/// A control message that has not been acknowledged.
#[derive(Serialize, Deserialize)]
struct Waiting {
    token: u64,
    to: [u8; 16],
    body: Vec<u8>,
    since: u64,
    next: u64,
    tries: u32,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    groups: Groups,
    #[serde(default)]
    waiting: Vec<Waiting>,
    /// By group id (hex).
    #[serde(default)]
    history: HashMap<String, Fetched>,
    /// Group messages no post office has taken yet.
    #[serde(default)]
    to_store: Vec<ToStore>,
}

/// How far a group's history has been read.
#[derive(Default, Serialize, Deserialize)]
struct Fetched {
    /// When we joined, in Unix milliseconds: nothing older is asked for.
    from: u64,
    /// The highest number read, per post office (hex).
    cursors: HashMap<String, u64>,
}

#[derive(Clone, Serialize, Deserialize)]
struct ToStore {
    key: [u8; 32],
    sealed: Vec<u8>,
}

impl ToStore {
    fn pid(&self) -> u64 {
        maarse_core::dedup::packet_id(PacketType::Channel, &member_address(&self.key), &self.sealed)
    }
}

/// Which group a channel address belongs to.
struct Listening {
    id: Id,
    key: [u8; 32],
    /// The key before the latest change.
    old: bool,
}

#[derive(Default)]
pub(super) struct NodeGroups {
    saved: Saved,
    listening: HashMap<Address, Listening>,
    next_token: u64,
    unsigned: HashMap<Id, Unsigned>,
    /// When we last wrote in each group.
    wrote: HashMap<Id, Instant>,
    /// Time and id of the messages shown or written, per group (hex).
    had: HashMap<String, VecDeque<(u32, MsgId)>>,
    old_key_told: HashMap<(Id, Address), Instant>,
    /// Received and not proven, and proven (whichever comes first).
    unproven: VecDeque<Seen>,
    proven: VecDeque<Seen>,
    unchecked: Vec<(Id, Address, Vec<MsgId>, [u8; 64])>,
    /// What this host keeps for others as a post office.
    store: crate::group_store::GroupStore,
    storing: bool,
    next_store: Option<Instant>,
    next_fetch: Option<Instant>,
    last_fetch: Option<Instant>,
}

impl NodeGroups {
    /// Whether this channel address is one of our private groups.
    pub(super) fn is_group(&self, channel: &[u8; 16]) -> bool {
        self.saved.groups.list.iter().any(|g| g.id == *channel)
    }
}

fn unix_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The channel address of a group with members.
fn member_address(key: &[u8; 32]) -> Address {
    group_address(&group_public(key))
}

/// Remembers a message. `false`: shown before, or too old to tell.
fn first_time(had: &mut VecDeque<(u32, MsgId)>, time: u32, msg: MsgId, now: u64) -> bool {
    let time64 = u64::from(time);
    if time64 + group::MAX_AGE_S < now || time64 > now + group::MAX_AHEAD_S || had.iter().any(|h| h.1 == msg) {
        return false;
    }
    if had.len() >= HAD {
        // What is older than all we remember may have been forgotten.
        let Some(oldest) = (0..had.len()).min_by_key(|&i| had[i].0) else { return false };
        if time < had[oldest].0 {
            return false;
        }
        had.remove(oldest);
    }
    had.push_back((time, msg));
    true
}

fn remember(list: &mut VecDeque<Seen>, seen: Seen) {
    if list.len() >= REMEMBER {
        list.pop_front();
    }
    list.push_back(seen);
}

impl NodeGroups {
    pub(super) fn load(dir: &std::path::Path) -> Self {
        let text = datafiles::read_text(dir, FILE);
        let saved: Saved = if text.trim().is_empty() {
            Saved::default()
        } else {
            serde_json::from_str(&text).unwrap_or_else(|_| {
                datafiles::keep_copy(dir, FILE, text.as_bytes());
                Saved::default()
            })
        };
        let next_token = saved.waiting.iter().map(|w| w.token + 1).max().unwrap_or(0);
        let store = crate::group_store::GroupStore::load(dir, unix_ms());
        let had = serde_json::from_str(&datafiles::read_text(dir, HAD_FILE)).unwrap_or_default();
        NodeGroups { saved, next_token, store, had, ..NodeGroups::default() }
    }
}

impl Node {
    /// Listens on the channel of every group we are in (also at start-up).
    pub(super) fn group_listen(&mut self) {
        let now = unix_ms();
        for g in &self.groups.saved.groups.list {
            if g.state == State::In {
                self.groups.saved.history.entry(hex(&g.id)).or_insert_with(|| Fetched { from: now, ..Fetched::default() });
            }
        }
        // Left or removed: a later return starts over.
        let groups = &self.groups.saved.groups;
        self.groups.saved.history.retain(|id, _| groups.list.iter().any(|g| g.state == State::In && hex(&g.id) == *id));
        self.groups.listening.clear();
        for g in &self.groups.saved.groups.list {
            if g.state != State::In {
                continue;
            }
            // The old key only matters to who can send the new one.
            let old = g.old_key.filter(|_| g.is_owner(&self.addr));
            for (key, old) in std::iter::once((g.key, false)).chain(old.map(|k| (k, true))) {
                self.groups.listening.insert(member_address(&key), Listening { id: g.id, key, old });
            }
        }
        let channels: Vec<Address> = self.groups.listening.keys().copied().collect();
        for ch in channels {
            if self.router.subscribe(ch).is_err() {
                self.log("too many channels: a group cannot be heard");
            }
        }
    }

    fn group_save(&mut self) {
        let Ok(json) = serde_json::to_string(&self.groups.saved) else { return };
        if let Err(e) = crate::private_file::write(&self.data_dir.join(FILE), json.as_bytes(), true) {
            self.log(format!("the groups could not be saved: {e}"));
        }
    }

    /// The events that describe one group, or that it is gone.
    fn group_events(&self, id: &Id) -> Vec<Event> {
        let Some(g) = self.groups.saved.groups.get(id) else {
            return vec![Event::Group { id: Address(*id), state: 3, role: 0, by: Address([0; 16]), name: text(b"") }];
        };
        let state = match g.state {
            State::Waiting => 0,
            State::In => 1,
            State::Out => 2,
        };
        // 2 the owner, 0 a member (3 asks to join).
        let role_of = |a: &[u8; 16]| if g.owner == *a { 2 } else { 0 };
        let mut events = vec![Event::Group {
            id: Address(*id),
            state,
            role: role_of(&self.addr.0),
            by: Address(g.owner),
            name: text(g.name.as_bytes()),
        }];
        events.extend(g.members.iter().map(|m| Event::GroupMember { id: Address(*id), addr: Address(*m), role: role_of(m) }));
        events.extend(g.requests.iter().map(|m| Event::GroupMember { id: Address(*id), addr: Address(*m), role: 3 }));
        events
    }

    pub(super) fn group_greet(&self, client: ClientId) {
        for g in &self.groups.saved.groups.list {
            for ev in self.group_events(&g.id) {
                self.send_client(client, &ev);
            }
        }
    }

    fn group_apply(&mut self, done: Done) {
        if done.send.is_empty() && done.changed.is_empty() {
            return;
        }
        for out in done.send {
            self.group_queue(out);
        }
        if !done.changed.is_empty() {
            self.group_listen();
            self.group_link_up();
        }
        self.group_save();
        for id in done.changed {
            for ev in self.group_events(&id) {
                self.broadcast(&ev);
            }
        }
        self.group_flush();
    }

    /// Queues a control message. A newer one about the same group to the same
    /// node takes the place of an older one of the same kind; a key and a
    /// removal notice replace each other.
    fn group_queue(&mut self, out: Out) {
        let kind = |b: &[u8]| match b.first() {
            Some(&crate::group::NO) => Some(crate::group::HEADER),
            k => k.copied(),
        };
        self.groups.saved.waiting.retain(|w| !(w.to == out.to.0 && kind(&w.body) == kind(&out.body) && w.body.get(1..17) == out.body.get(1..17)));
        let token = self.groups.next_token;
        self.groups.next_token += 1;
        self.groups.saved.waiting.push(Waiting { token, to: out.to.0, body: out.body, since: u64::from(unix_now()), next: 0, tries: 0 });
    }

    fn group_flush(&mut self) {
        let now = u64::from(unix_now());
        let due: Vec<(u64, Address, Vec<u8>)> = self
            .groups
            .saved
            .waiting
            .iter()
            .filter(|w| w.next <= now)
            .map(|w| (w.token, Address(w.to), w.body.clone()))
            .collect();
        for (token, to, body) in due {
            let mut plain = vec![content::GROUP];
            plain.extend_from_slice(&body);
            let sent = if self.known.contains_key(&to) {
                self.send_sealed(to, &plain, Pending::Group(token)).is_ok()
            } else {
                if self.dht_can_lookup() {
                    self.dht_maybe_lookup(to);
                }
                false
            };
            if let Some(w) = self.groups.saved.waiting.iter_mut().find(|w| w.token == token) {
                // A node that has not been heard is looked at again soon; a
                // message that went out waits longer each time.
                let wait = if sent { RETRY[(w.tries as usize).min(RETRY.len() - 1)] } else { RETRY[0] };
                w.tries += u32::from(sent);
                w.next = now + wait;
            }
        }
    }

    pub(super) fn group_acked(&mut self, token: u64) {
        self.groups.saved.waiting.retain(|w| w.token != token);
        self.group_save();
    }

    /// A node was heard: what waits for it goes out now.
    pub(super) fn group_heard(&mut self, who: Address) {
        // A proof that waited for this sender's key.
        let (now, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.groups.unchecked).into_iter().partition(|p| p.1 == who);
        self.groups.unchecked = later;
        for (id, from, ids, signature) in now {
            self.group_proof(id, from, ids, signature);
        }
        let soon = u64::from(unix_now());
        let mut any = false;
        for w in &mut self.groups.saved.waiting {
            // Not sooner than a minute after the last try.
            if w.to == who.0 && w.next > soon && (w.tries == 0 || w.next - soon < RETRY[(w.tries as usize - 1).min(RETRY.len() - 1)].saturating_sub(RETRY[0])) {
                w.next = soon;
                any = true;
            }
        }
        if any {
            self.group_flush();
        }
    }

    pub(super) fn group_maintain(&mut self) {
        let due = |t: Option<Instant>| t.is_none_or(|t| t <= Instant::now());
        if due(self.groups.next_fetch) {
            self.group_fetch();
        }
        if due(self.groups.next_store) {
            self.group_send_stores();
        }
        let now = u64::from(unix_now());
        let before = self.groups.saved.waiting.len();
        self.groups.saved.waiting.retain(|w| now.saturating_sub(w.since) < GIVE_UP);
        if self.groups.saved.waiting.len() != before {
            self.group_save();
        }
        if self.groups.saved.waiting.iter().any(|w| w.next <= now) {
            self.group_flush();
        }
        // Quiet for a while: prove what has been written since the last proof.
        let quiet: Vec<Id> = self
            .groups
            .unsigned
            .iter()
            .filter(|(_, u)| u.last.elapsed() >= Duration::from_secs(group::PROVE_AFTER_QUIET_S))
            .map(|(id, _)| *id)
            .collect();
        for id in quiet {
            if let Some(u) = self.groups.unsigned.remove(&id) {
                self.group_prove(id, &u.ids);
            }
        }
    }

    /// Puts a line on the group's channel. `false`: it does not fit, or we are
    /// not in the group.
    fn group_line(&mut self, id: Id, nonce: [u8; 8], line: &[u8]) -> bool {
        let Some(key) = self.groups.saved.groups.get(&id).filter(|g| g.state == State::In).map(|g| g.key) else { return false };
        let dest = member_address(&key);
        let mut ct = [0u8; 255];
        let Some(actions) = seal::seal_channel(&key, &self.addr, nonce, line, &mut ct)
            .ok()
            .and_then(|n| self.router.send_channel_in(dest, 0, &ct[..n]).ok())
        else {
            return false;
        };
        self.apply_channel(actions.into_iter().collect());
        self.group_deposit(&key, &ct[..(line.len() + maarse_crypto::seal::CHANNEL_OVERHEAD)]);
        true
    }

    // ---------- history at post offices ----------

    /// Takes a group message from `by` (we are a post office).
    pub(super) fn group_serve_store(&mut self, by: Address, public: &[u8; 32], time: u64, signature: &[u8; 64], sealed: &[u8]) -> bool {
        let data = group_store::request_data(&self.addr, time, Some(sealed), 0);
        unix_ms().abs_diff(time) <= group_store::REQUEST_SLACK_MS
            && verify_group_request(public, &data, signature)
            && self.groups.store.store(group_address(public), by, sealed, unix_ms())
    }

    pub(super) fn group_serve_fetch(&mut self, public: &[u8; 32], time: u64, signature: &[u8; 64], after: u64) -> Vec<(u64, Vec<u8>)> {
        let data = group_store::request_data(&self.addr, time, None, after);
        if unix_ms().abs_diff(time) > group_store::REQUEST_SLACK_MS || !verify_group_request(public, &data, signature) {
            return Vec::new();
        }
        self.groups.store.fetch(group_address(public), after, unix_ms())
    }

    /// Do we keep history ourselves, for others to fetch?
    fn group_self_keeps(&self) -> bool {
        self.dht.public_ep.is_some() && !self.no_post_office
    }

    /// Puts a group message into the post offices' history.
    fn group_deposit(&mut self, key: &[u8; 32], sealed: &[u8]) {
        let item = ToStore { key: *key, sealed: sealed.to_vec() };
        if self.group_self_keeps() {
            self.groups.store.store(member_address(key), self.addr, sealed, unix_ms());
        }
        if self.groups.saved.to_store.len() >= MAX_TO_STORE {
            self.groups.saved.to_store.remove(0);
        }
        self.groups.saved.to_store.push(item);
        self.group_save();
        self.group_send_stores();
    }

    fn group_send_stores(&mut self) {
        if self.groups.storing || self.groups.saved.to_store.is_empty() {
            return;
        }
        let Some(tx) = self.tx.clone() else { return };
        let jobs: Vec<(ToStore, Vec<Contact>)> = self
            .groups
            .saved
            .to_store
            .iter()
            .map(|i| (i.clone(), self.mail_replicas(&member_address(&i.key))))
            .filter(|(_, r)| !r.is_empty())
            .collect();
        self.groups.next_store = Some(Instant::now() + FETCH_SOONEST);
        if jobs.is_empty() {
            return;
        }
        let identity = self.identity.clone();
        let my_ep = self.dht.public_ep.clone();
        let configured = self.dht.allowed_endpoints.clone();
        let allow_legacy = self.mail_replica_ids.is_empty();
        self.groups.storing = self.start_mail_job(move || {
            let mut done = Vec::new();
            for (item, replicas) in jobs {
                let pid = item.pid();
                let public = group_public(&item.key);
                let mut taken = false;
                for c in replicas {
                    let time = unix_ms();
                    let data = group_store::request_data(&c.id, time, Some(&item.sealed), 0);
                    let signature = sign_group_request(&item.key, &data);
                    let request = dht::Req::GroupStore { public, time, signature, sealed: item.sealed.clone() };
                    let response = dht::rpc(&c, &configured, &identity, my_ep.as_deref(), &request, allow_legacy);
                    taken |= matches!(response, Some((_, dht::Resp::Stored(true))));
                }
                if taken {
                    done.push(pid);
                }
            }
            let _ = tx.send(In::GroupStored { done });
        });
    }

    pub(super) fn group_stored(&mut self, done: Vec<u64>) {
        self.groups.storing = false;
        if done.is_empty() {
            return;
        }
        self.groups.saved.to_store.retain(|i| !done.contains(&i.pid()));
        self.group_save();
        // What was written while these were on their way.
        self.group_send_stores();
    }

    /// The history is worth asking for soon (a link came up, a group changed).
    pub(super) fn group_link_up(&mut self) {
        let soonest = self.groups.last_fetch.map_or_else(Instant::now, |t| t + FETCH_SOONEST);
        // A moment for the link's first hellos and the backbone contacts.
        self.groups.next_fetch = Some(soonest.max(Instant::now() + Duration::from_secs(3)));
    }

    /// Asks the post offices for what we have not read of our groups.
    fn group_fetch(&mut self) {
        self.groups.next_fetch = Some(Instant::now() + FETCH_EVERY);
        let Some(tx) = self.tx.clone() else { return };
        // One job for all of them: the number of jobs at once is limited.
        let mut wanted = Vec::new();
        let mine: Vec<(Id, [u8; 32])> =
            self.groups.saved.groups.list.iter().filter(|g| g.state == State::In).map(|g| (g.id, g.key)).collect();
        for (id, key) in mine {
            let address = member_address(&key);
            let Some(h) = self.groups.saved.history.get(&hex(&id)) else { continue };
            let from = h.from.saturating_sub(CLOCK_SLACK_MS);
            let cursors = h.cursors.clone();
            let cursor = |who: &Address| cursors.get(&hex(&who.0)).copied().unwrap_or(0).max(from);
            if self.group_self_keeps() {
                let me = self.addr;
                let items = self.groups.store.fetch(address, cursor(&me), unix_ms());
                if !items.is_empty() {
                    self.group_fetched(id, me, key, items);
                }
            }
            let replicas: Vec<(Contact, u64)> =
                self.mail_replicas(&address).into_iter().map(|c| (c.clone(), cursor(&c.id))).collect();
            if replicas.is_empty() {
                // No contacts yet: ask again soon.
                self.groups.next_fetch = Some(Instant::now() + FETCH_SOONEST);
                continue;
            }
            wanted.push((id, key, replicas));
        }
        if wanted.is_empty() {
            return;
        }
        self.groups.last_fetch = Some(Instant::now());
        let identity = self.identity.clone();
        let my_ep = self.dht.public_ep.clone();
        let configured = self.dht.allowed_endpoints.clone();
        let allow_legacy = self.mail_replica_ids.is_empty();
        self.start_mail_job(move || {
            for (id, key, replicas) in wanted {
                let public = group_public(&key);
                for (c, mut after) in replicas {
                    for _ in 0..MAX_PAGES {
                        let time = unix_ms();
                        let signature = sign_group_request(&key, &group_store::request_data(&c.id, time, None, after));
                        let request = dht::Req::GroupFetch { public, time, signature, after };
                        let response = dht::rpc(&c, &configured, &identity, my_ep.as_deref(), &request, allow_legacy);
                        let Some((_, dht::Resp::GroupItems(items))) = response else { break };
                        let Some(last) = items.iter().map(|i| i.0).max().filter(|l| *l > after) else { break };
                        after = last;
                        let _ = tx.send(In::GroupFetched { id, replica: c.id, key, items });
                    }
                }
            }
        });
    }

    /// History from a post office: read like messages heard on the channel.
    pub(super) fn group_fetched(&mut self, id: Id, replica: Address, key: [u8; 32], items: Vec<(u64, Vec<u8>)>) {
        // The key may have changed, or we may have left, since we asked.
        if self.groups.saved.groups.get(&id).is_none_or(|g| g.state != State::In || g.key != key) {
            return;
        }
        let dest = member_address(&key);
        let Some(last) = items.iter().map(|i| i.0).max() else { return };
        self.rx_radio = false;
        for (_, sealed) in &items {
            self.group_channel(dest, sealed, 0, 0);
        }
        if let Some(h) = self.groups.saved.history.get_mut(&hex(&id)) {
            let cursor = h.cursors.entry(hex(&replica.0)).or_insert(0);
            *cursor = last.max(*cursor);
            self.group_save();
        }
    }

    fn group_sign(&self, id: &Id, earlier: &[MsgId], own: Option<MsgId>) -> Proof {
        let ids: Vec<MsgId> = earlier.iter().copied().chain(own).collect();
        let signature = self.identity.sign_group_proof(&group::proof_data(id, &self.addr, &ids));
        Proof { earlier: earlier.to_vec(), signature }
    }

    /// A proof on its own.
    fn group_prove(&mut self, id: Id, ids: &[MsgId]) {
        let line = group::proof_line(&self.group_sign(&id, ids, None), None);
        let mut nonce = [0u8; 8];
        OsRng.fill_bytes(&mut nonce);
        self.group_line(id, nonce, &line);
    }

    /// `from`'s signature over `ids`: those messages are proven.
    fn group_proof(&mut self, id: Id, from: Address, ids: Vec<MsgId>, signature: [u8; 64]) {
        let Some(who) = self.known.get(&from).copied() else {
            if self.groups.unchecked.len() < MAX_UNCHECKED {
                self.groups.unchecked.push((id, from, ids, signature));
            }
            if self.dht_can_lookup() {
                self.dht_maybe_lookup(from);
            }
            return;
        };
        if !who.verify_group_proof(&group::proof_data(&id, &from, &ids), &signature) {
            return self.log(format!("a false sender proof in the name of {} was ignored", short(&from)));
        }
        let peer = self.person_peer(&from);
        for msg in ids {
            let seen = (id, from, msg);
            remember(&mut self.groups.proven, seen);
            if let Some(i) = self.groups.unproven.iter().position(|s| *s == seen) {
                self.groups.unproven.remove(i);
            }
            let msg = u64::from_le_bytes(msg);
            if let Some(h) = self.hist.store.as_mut() {
                h.confirm(Address(id), peer, msg);
            }
            self.broadcast(&Event::GroupMark { id: Address(id), msg, state: 1 });
        }
    }

    /// Shows a member's message, marked as not proven unless it already is.
    fn group_show(&mut self, id: Id, from: Address, msg: MsgId, hops: u8, region: u16, body: &[u8]) {
        let seen = (id, from, msg);
        // The same message again (replayed after the packet was forgotten).
        if self.groups.unproven.contains(&seen) {
            return;
        }
        let proven = self.groups.proven.contains(&seen);
        let peer = self.person_peer(&from);
        self.lookup_sender_name(from);
        self.broadcast(&Event::ChannelReceived { channel: Address(id), from: peer, hops, region, text: text(body) });
        if proven {
            return;
        }
        remember(&mut self.groups.unproven, seen);
        let msg = u64::from_le_bytes(msg);
        if let Some(h) = self.hist.store.as_mut() {
            h.unproven_last(Address(id), peer, msg);
        }
        self.broadcast(&Event::GroupMark { id: Address(id), msg, state: 0 });
    }

    pub(super) fn on_group(&mut self, from: Address, body: &[u8]) {
        let me = self.addr;
        let done = self.groups.saved.groups.received(me, from, body, &mut OsRng);
        self.group_apply(done);
    }

    /// A channel message on a group's address. `false`: not a group.
    pub(super) fn group_channel(&mut self, dest: Address, payload: &[u8], hops: u8, region: u16) -> bool {
        let Some(l) = self.groups.listening.get(&dest) else { return false };
        let (id, key, old) = (l.id, l.key, l.old);
        let pid = maarse_core::dedup::packet_id(PacketType::Channel, &dest, payload);
        if self.seen.sender(pid).is_some() {
            return true;
        }
        let mut out = [0u8; 256];
        let Ok((from, n)) = seal::open_channel(&key, payload, &mut out) else { return true };
        self.seen.add(pid, from);
        if from == self.addr {
            return true;
        }
        if old {
            let told = self.groups.old_key_told.get(&(id, from)).is_some_and(|t| t.elapsed() < OLD_KEY_EVERY);
            if !told && let Some(out) = self.groups.saved.groups.old_key_used(self.addr, &id, from) {
                self.groups.old_key_told.insert((id, from), Instant::now());
                self.group_apply(Done { send: vec![out], changed: Vec::new() });
            }
            return true;
        }
        let Some((body, proof)) = group::parse_line(&out[..n]) else { return true };
        let own = body.map(|(time, t)| group::msg_id(&id, &from, &payload[..8], time, t));
        if from == self.addr {
            // Our own come back through a post office. One we did not write
            // is a member writing in our name.
            if let Some(msg) = own
                && !self.groups.had.get(&hex(&id)).is_some_and(|h| h.iter().any(|h| h.1 == msg))
            {
                self.log("someone wrote in a group in our name");
                self.broadcast(&Event::GroupMark { id: Address(id), msg: u64::from_le_bytes(msg), state: 2 });
            }
            return true;
        }
        // Heard over radio: the sender may have no internet.
        if self.rx_radio {
            self.group_deposit(&key, payload);
        }
        let peer = self.person_peer(&from);
        if let Some(((time, body), msg)) = body.zip(own) {
            if !self.group_first_time(id, time, msg) {
                return true;
            }
            // Written by another of our devices, if its signature says so.
            let signed = proof.as_ref().is_some_and(|p| {
                let ids: Vec<MsgId> = p.earlier.iter().copied().chain(own).collect();
                self.known.get(&from).is_some_and(|who| who.verify_group_proof(&group::proof_data(&id, &from, &ids), &p.signature))
            });
            if signed && self.is_own_person(&peer) {
                self.hist_sent(0, crate::history::KIND_CHANNEL, Address(id), 0, body);
            } else {
                self.group_show(id, from, msg, hops, region, body);
            }
        }
        if let Some(proof) = proof {
            let ids = proof.earlier.into_iter().chain(own).collect();
            self.group_proof(id, from, ids, proof.signature);
        }
        true
    }

    /// Remembers a message of the group. `false`: seen before, or too old.
    fn group_first_time(&mut self, id: Id, time: u32, msg: MsgId) -> bool {
        let new = first_time(self.groups.had.entry(hex(&id)).or_default(), time, msg, u64::from(unix_now()));
        if new
            && let Ok(json) = serde_json::to_string(&self.groups.had)
            && let Err(e) = crate::private_file::write(&self.data_dir.join(HAD_FILE), json.as_bytes(), true)
        {
            self.log(format!("the groups' message list could not be saved: {e}"));
        }
        new
    }

    /// Takes the group commands, and messages written to a group.
    pub(super) fn group_command(&mut self, client: ClientId, cmd: Command) -> Option<Command> {
        match cmd {
            Command::Group { req, op, id, addr, name } => {
                let name = String::from_utf8_lossy(&name).to_string();
                let me = self.addr;
                let groups = &mut self.groups.saved.groups;
                let result = match op {
                    op::LIST => {
                        self.group_greet(client);
                        return None;
                    }
                    op::CREATE => groups.create(me, &name, &mut OsRng),
                    op::ASK => groups.ask(me, id.0, addr, &name),
                    op::LET_IN => groups.let_in(me, id.0, addr),
                    op::REFUSE => groups.refuse(me, id.0, addr),
                    op::REMOVE => groups.remove(me, id.0, addr, &mut OsRng),
                    op::LEAVE => groups.leave(me, id.0),
                    _ => Err(crate::group::Refused::Unknown),
                };
                match result {
                    Ok(done) => self.group_apply(done),
                    Err(e) => {
                        let why = match e {
                            crate::group::Refused::NotAllowed => "Only the owner can do that",
                            crate::group::Refused::Unknown => "No such group or member",
                            crate::group::Refused::Full => "The limit is reached",
                        };
                        self.send_client(client, &err_ev(req, error_code::NOT_IN_CHANNEL, why));
                    }
                }
                None
            }
            Command::SendChannel { req, channel, text: msg } if self.groups.saved.groups.get(&channel.0).is_some() => {
                self.group_send(client, req, channel, &msg);
                None
            }
            other => Some(other),
        }
    }

    fn group_send(&mut self, client: ClientId, req: u16, group_id: Address, msg: &[u8]) {
        let id = group_id.0;
        if self.groups.saved.groups.get(&id).is_none_or(|g| g.state != State::In) {
            return self.send_client(client, &err_ev(req, error_code::NOT_IN_CHANNEL, "Not a member of the group"));
        }
        let mut nonce = [0u8; 8];
        OsRng.fill_bytes(&mut nonce);
        let time = unix_now();
        let own = group::msg_id(&id, &self.addr, &nonce, time, msg);
        let earlier = self.groups.unsigned.get(&id).map(|u| u.ids.clone()).unwrap_or_default();
        // Without a radio a signature costs no airtime: on every message.
        let radio = self.links.values().any(|(n, _)| !crate::extra_links::is_backbone(n));
        // After a pause one signed packet beats a message and a proof later.
        let paused = self.groups.wrote.get(&id).is_none_or(|t| t.elapsed().as_secs() >= group::PROVE_DIRECT_AFTER_S);
        let sign = !radio || paused || earlier.len() + 1 >= group::PROVE_EVERY;
        let with_proof = sign && {
            let line = group::proof_line(&self.group_sign(&id, &earlier, Some(own)), Some((time, msg)));
            self.group_line(id, nonce, &line)
        };
        if !with_proof && !self.group_line(id, nonce, &group::text_line(time, msg)) {
            return self.send_client(client, &err_ev(req, error_code::TOO_LARGE, "The message is too long"));
        }
        self.groups.wrote.insert(id, Instant::now());
        self.group_first_time(id, time, own);
        self.send_client(client, &Event::Sent { req, msg_id: 0 });
        self.hist_sent(client, crate::history::KIND_CHANNEL, group_id, 0, msg);
        if with_proof {
            self.groups.unsigned.remove(&id);
            return;
        }
        let mut ids = earlier;
        ids.push(own);
        if sign {
            // Too long to carry its own proof: the proof follows it.
            self.group_prove(id, &ids);
            self.groups.unsigned.remove(&id);
        } else {
            self.groups.unsigned.insert(id, Unsigned { ids, last: Instant::now() });
        }
    }
}
