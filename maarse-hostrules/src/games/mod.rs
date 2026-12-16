//! Small turn-based games between two contacts. The rules and the protocol
//! live here, so the Android app and the web client cannot disagree: both
//! call [`handle`] with their saved games and one request.
//!
//! A game message is an ordinary text in an end-to-end encrypted direct
//! message: a readable line and a few bytes as `[mg1:<base64url>]`. So post
//! offices, delivery ticks and history work as for any message, and a client
//! without games still shows something a person can read.
//!
//! The format, what cheating it stops and how to add a game:
//! docs/reference/games.md.
//!
//! The caller must pass as `peer` the sender the node has authenticated, and
//! only for direct messages.

mod backgammon;
mod chess;
pub mod fair;
mod four;
mod rps;
mod words;
#[cfg(test)]
mod tests;

pub use words::{languages as word_languages, set_word_list, word_list_fingerprint};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// Before the bytes of a game message.
pub const MARK: &str = " [mg1:";
/// A challenge older than this (read from a history) is not offered.
const CHALLENGE_AGE: u64 = 30 * 86_400;
/// Games kept; the oldest finished ones go first, then unanswered invitations.
const MAX_GAMES: usize = 100;
/// Unanswered challenges to or from one contact.
const MAX_INVITES: usize = 3;
/// A repeated request from the other side is answered at most this often
/// (seconds), so reading the same history again sends nothing.
const ANSWER_EVERY: u64 = 60;

const CHALLENGE: u8 = 0;
const PLAY: u8 = 1;
const DECLINE: u8 = 2;
const RESIGN: u8 = 3;
/// In the first byte: "send me your answer again".
const NUDGE: u8 = 0x80;
/// Bytes of the previous state's hash in a move.
const PREV: usize = 6;

/// What every game knows about the message it handles.
#[derive(Clone, Copy)]
pub struct Ctx {
    /// The game's ID.
    pub id: u32,
    /// The number of the message in the game (0 = the challenge).
    pub seq: u16,
}

/// One game's rules. Player 0 is the challenger, player 1 the challenged.
trait Rules {
    /// The challenger's side of the challenge, with its first choice if the
    /// game wants one: the bytes to send.
    fn open(&mut self, ctx: Ctx, choice: &str, rng: &mut dyn FnMut(&mut [u8])) -> Result<Vec<u8>, &'static str>;
    /// The challenged side reads the challenge.
    fn opened(&mut self, ctx: Ctx, payload: &[u8]) -> Result<(), &'static str>;
    /// Who moves; `None` when the game is over.
    fn turn(&self) -> Option<u8>;
    /// `Some(Some(player))` won, `Some(None)` a draw.
    fn outcome(&self) -> Option<Option<u8>>;
    /// Our move: checks it, applies it and returns the bytes to send. Nothing
    /// changes when it fails.
    fn compose(&mut self, ctx: Ctx, me: u8, choice: &str, rng: &mut dyn FnMut(&mut [u8])) -> Result<Vec<u8>, &'static str>;
    /// The other side's move: checked and applied. Nothing changes when it
    /// fails.
    fn apply(&mut self, ctx: Ctx, player: u8, payload: &[u8]) -> Result<(), &'static str>;
    /// A move that needs no person, played at once.
    fn forced(&self, _me: u8) -> Option<&'static str> {
        None
    }
    /// What the screen shows, seen from `me`.
    fn view(&self, me: u8) -> Value;
    /// The screen while a move made of several parts is being chosen: `None`
    /// when those parts are not allowed. Changes nothing.
    fn preview(&self, _me: u8, _choice: &str) -> Option<Value> {
        None
    }
}

/// The games there are. A new one: a module with [`Rules`], a line here and
/// in [`Board`], and a board in both clients.
struct Kind {
    code: u8,
    key: &'static str,
    name: &'static str,
    rules: &'static str,
    /// The challenger chooses when challenging.
    first_choice: bool,
}

const KINDS: [Kind; 5] = [
    Kind { code: 1, key: "four", name: "Four in a row", rules: "Take turns dropping a disc. Four in a line wins.", first_choice: false },
    Kind { code: 2, key: "rps", name: "Rock, paper, scissors", rules: "Choose in secret. Best of five: first to three rounds wins.", first_choice: true },
    Kind { code: 3, key: "chess", name: "Chess", rules: "Checkmate the other king. Drag or tap a piece to see where it can go.", first_choice: false },
    Kind { code: 4, key: "backgammon", name: "Backgammon", rules: "Bring your checkers home and off the board first. Yours are green: move them round to the bottom right, then take them off. Drag or tap a checker to see where it can go. A green tint marks the points where the last move ended.", first_choice: false },
    Kind { code: 5, key: "words", name: "Tilewords", rules: "Build words with your tiles on the board. Each of you has your own bag. Score with premium squares.", first_choice: true },
];

#[derive(Clone, Serialize, Deserialize)]
enum Board {
    Four(four::Four),
    Rps(rps::Rps),
    Chess(chess::Chess),
    Backgammon(Box<backgammon::Backgammon>),
    Words(Box<words::Words>),
    /// Only remembered, so that a late or repeated challenge is not offered.
    Gone,
}

impl Board {
    fn new(code: u8) -> Option<Board> {
        match code {
            1 => Some(Board::Four(Default::default())),
            2 => Some(Board::Rps(Default::default())),
            3 => Some(Board::Chess(Default::default())),
            4 => Some(Board::Backgammon(Default::default())),
            5 => Some(Board::Words(Default::default())),
            _ => None,
        }
    }

    fn code(&self) -> u8 {
        match self {
            Board::Four(_) => 1,
            Board::Rps(_) => 2,
            Board::Chess(_) => 3,
            Board::Backgammon(_) => 4,
            Board::Words(_) => 5,
            Board::Gone => 0,
        }
    }

    fn rules(&mut self) -> Option<&mut dyn Rules> {
        match self {
            Board::Four(g) => Some(g),
            Board::Rps(g) => Some(g),
            Board::Chess(g) => Some(g),
            Board::Backgammon(g) => Some(&mut **g),
            Board::Words(g) => Some(&mut **g),
            Board::Gone => None,
        }
    }

    fn read(&self) -> Option<&dyn Rules> {
        match self {
            Board::Four(g) => Some(g),
            Board::Rps(g) => Some(g),
            Board::Chess(g) => Some(g),
            Board::Backgammon(g) => Some(&**g),
            Board::Words(g) => Some(&**g),
            Board::Gone => None,
        }
    }
}

/// A game that ended by something other than the board.
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
enum End {
    /// The challenged player said no.
    Declined,
    /// The challenger took the challenge back.
    Cancelled,
    GaveUp(u8),
    /// Another screen or device of ours plays it.
    Elsewhere,
}

#[derive(Clone, Serialize, Deserialize)]
struct Game {
    peer: String,
    id: u32,
    me: u8,
    board: Board,
    /// Hash chained over the challenge and every move.
    head: [u8; 32],
    /// A short hash of each message, to tell a repeat from a rewrite. Its
    /// length is the number of the next message.
    log: Vec<u64>,
    end: Option<End>,
    /// Our latest message, to send again.
    mine: Option<Vec<u8>>,
    answered: u64,
    updated: u64,
    warning: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct Store {
    games: Vec<Game>,
}

#[derive(Deserialize)]
struct Request {
    /// "list", "challenge", "move", "preview", "decline", "resign", "again",
    /// "remove" or "receive".
    op: String,
    #[serde(default)]
    peer: String,
    #[serde(default)]
    game: String,
    #[serde(default)]
    id: String,
    #[serde(default)]
    choice: String,
    #[serde(default)]
    text: String,
    /// For "receive": we sent this text ourselves (seen on another screen).
    #[serde(default)]
    outgoing: bool,
    /// For "receive": when the message came (Unix s, 0 = now).
    #[serde(default)]
    ts: u64,
    /// For "receive": other addresses of the same person as `peer` (the node
    /// knows the signed device links). A game offered to one of them is moved
    /// to `peer`, the address its answers come from.
    #[serde(default)]
    same: Vec<String>,
    now: u64,
}

struct Wire {
    kind: u8,
    nudge: bool,
    game: u8,
    id: u32,
    seq: u16,
    prev: [u8; PREV],
    payload: Vec<u8>,
}

impl Wire {
    fn short(kind: u8, game: u8, id: u32) -> Wire {
        Wire { kind, nudge: false, game, id, seq: 0, prev: [0; PREV], payload: Vec::new() }
    }

    fn encode(&self) -> Vec<u8> {
        let mut v = vec![self.kind | if self.nudge { NUDGE } else { 0 }, self.game];
        v.extend_from_slice(&self.id.to_le_bytes());
        if self.kind == PLAY {
            v.extend_from_slice(&self.seq.to_le_bytes());
            v.extend_from_slice(&self.prev);
        }
        v.extend_from_slice(&self.payload);
        v
    }

    fn decode(b: &[u8]) -> Option<Wire> {
        let first = *b.first()?;
        let (kind, nudge) = (first & !NUDGE, first & NUDGE != 0);
        if kind > RESIGN {
            return None;
        }
        let mut w = Wire::short(kind, *b.get(1)?, u32::from_le_bytes(b.get(2..6)?.try_into().ok()?));
        w.nudge = nudge;
        let mut at = 6;
        if kind == PLAY {
            w.seq = u16::from_le_bytes(b.get(6..8)?.try_into().ok()?);
            w.prev = b.get(8..8 + PREV)?.try_into().ok()?;
            at = 8 + PREV;
        }
        w.payload = b.get(at..)?.to_vec();
        Some(w)
    }

    /// The short hash kept in the log (without the nudge bit).
    fn print(&self) -> u64 {
        let mut h = Sha256::new();
        h.update([self.kind, self.game]);
        h.update(self.seq.to_le_bytes());
        h.update(self.prev);
        h.update(&self.payload);
        u64::from_le_bytes(h.finalize()[..8].try_into().unwrap())
    }
}

fn first_head(game: u8, id: u32, payload: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"maarse-games v1");
    h.update([game]);
    h.update(id.to_le_bytes());
    h.update(payload);
    h.finalize().into()
}

fn next_head(head: &[u8; 32], seq: u16, payload: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(head);
    h.update(seq.to_le_bytes());
    h.update(payload);
    h.finalize().into()
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn b64(data: &[u8]) -> String {
    let mut out = String::new();
    for c in data.chunks(3) {
        let n = c.iter().enumerate().fold(0u32, |n, (i, b)| n | (*b as u32) << (16 - 8 * i));
        for i in 0..=c.len() {
            out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    out
}

fn unb64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut n, mut bits) = (0u32, 0);
    for c in s.bytes() {
        n = (n << 6 | B64.iter().position(|x| *x == c)? as u32) & 0x3fff;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((n >> bits) as u8);
        }
    }
    Some(out)
}

/// The game bytes in a message text, if it is a game message.
fn parse_text(text: &str) -> Option<Wire> {
    let body = text.strip_suffix(']')?;
    let at = body.rfind(MARK)?;
    Wire::decode(&unb64(&body[at + MARK.len()..])?)
}

/// The text to send: a line for people and the bytes for the games.
/// `withdrawn`: the game ended because the offer was taken back.
fn message(w: &Wire, withdrawn: bool) -> String {
    let name = KINDS.iter().find(|k| k.code == w.game).map_or("Game", |k| k.name);
    let line = match w.kind {
        CHALLENGE => format!("Shall we play {name}? (Needs Games in Må:rse.)"),
        PLAY => format!("{name}: my move"),
        DECLINE => format!("{name}: no thanks"),
        _ if withdrawn => format!("{name}: I take it back"),
        _ => format!("{name}: I give up"),
    };
    format!("{line}{MARK}{}]", b64(&w.encode()))
}

fn id_text(id: u32) -> String {
    format!("{id:08x}")
}

struct Run<'a> {
    store: Store,
    send: Vec<(String, String)>,
    changed: bool,
    preview: Option<Value>,
    rng: &'a mut dyn FnMut(&mut [u8]),
    now: u64,
}

impl Game {
    fn new(peer: &str, id: u32, me: u8, board: Board, head: [u8; 32], first: u64, now: u64) -> Game {
        Game { peer: peer.into(), id, me, board, head, log: vec![first], end: None, mine: None, answered: 0, updated: now, warning: None }
    }

    fn over(&self) -> bool {
        self.end.is_some() || self.board.read().is_none_or(|r| r.outcome().is_some())
    }

    /// The challenge has not been answered.
    fn unanswered(&self) -> bool {
        self.log.len() == 1 && self.end.is_none()
    }

    fn status(&self) -> &'static str {
        match self.end {
            Some(End::Declined) => return if self.me == 0 { "declined" } else { "refused" },
            Some(End::Cancelled) => return "cancelled",
            Some(End::GaveUp(who)) => return if who == self.me { "lost" } else { "won" },
            Some(End::Elsewhere) => return "elsewhere",
            None => {}
        }
        let Some(r) = self.board.read() else { return "cancelled" };
        match r.outcome() {
            Some(Some(w)) if w == self.me => "won",
            Some(Some(_)) => "lost",
            Some(None) => "draw",
            None if self.unanswered() && self.me == 1 => "invited",
            None if self.unanswered() => "offered",
            None if r.turn() == Some(self.me) => "your_turn",
            None => "waiting",
        }
    }

    fn view(&self) -> Option<Value> {
        let r = self.board.read()?;
        let k = KINDS.iter().find(|k| k.code == self.board.code())?;
        let mine_to_move = !self.over() && r.turn() == Some(self.me);
        Some(json!({
            "peer": self.peer,
            "id": id_text(self.id),
            "game": k.key,
            "name": k.name,
            "rules": k.rules,
            "status": self.status(),
            "your_turn": mine_to_move,
            "finished": self.over(),
            "gave_up": matches!(self.end, Some(End::GaveUp(_))),
            "send_again": self.end != Some(End::Elsewhere) && self.mine.is_some() && !mine_to_move,
            "updated": self.updated,
            "warning": self.warning,
            "board": r.view(self.me),
        }))
    }
}

impl Run<'_> {
    fn find(&self, peer: &str, id: u32) -> Option<usize> {
        self.store.games.iter().position(|g| g.id == id && g.peer == peer)
    }

    /// A device and its account are one person: a game offered to a linked
    /// device is answered from the account (or the other way round). Moves the
    /// game to `peer` when it was made with another address of the same person.
    fn rehome(&mut self, peer: &str, id: u32, same: &[String]) {
        if self.find(peer, id).is_some() {
            return;
        }
        let same: Vec<String> = same.iter().map(|s| s.to_ascii_lowercase()).collect();
        if let Some(g) = self.store.games.iter_mut().find(|g| g.id == id && g.peer != peer && same.contains(&g.peer)) {
            g.peer = peer.into();
            self.changed = true;
        }
    }

    fn add(&mut self, g: Game) -> usize {
        self.store.games.push(g);
        while self.store.games.len() > MAX_GAMES {
            // Never the one just added.
            let games = &self.store.games[..self.store.games.len() - 1];
            let rank = |g: &Game| match () {
                _ if g.over() => 0,
                // Anybody can send these: they must not push out a game.
                _ if g.me == 1 && g.unanswered() => 1,
                _ => 2,
            };
            let drop = (0..games.len()).min_by_key(|i| (rank(&games[*i]), games[*i].updated)).unwrap_or(0);
            self.store.games.remove(drop);
        }
        self.changed = true;
        self.store.games.len() - 1
    }

    fn out(&mut self, i: usize, w: Wire) {
        let g = &mut self.store.games[i];
        g.mine = Some(w.encode());
        g.updated = self.now;
        self.send.push((g.peer.clone(), message(&w, g.end == Some(End::Cancelled))));
        self.changed = true;
    }

    fn open_invites(&self, peer: &str, me: u8) -> usize {
        self.store.games.iter().filter(|g| g.peer == peer && g.me == me && g.unanswered()).count()
    }

    fn challenge(&mut self, peer: &str, key: &str, choice: &str) -> Result<(), &'static str> {
        let k = KINDS.iter().find(|k| k.key == key).ok_or("Unknown game")?;
        if self.open_invites(peer, 0) >= MAX_INVITES {
            return Err("Wait for an answer to the games you have already offered");
        }
        let mut raw = [0u8; 4];
        (self.rng)(&mut raw);
        let id = u32::from_le_bytes(raw);
        if self.find(peer, id).is_some() {
            return Err("Try again");
        }
        let mut board = Board::new(k.code).ok_or("Unknown game")?;
        let payload = board.rules().ok_or("Unknown game")?.open(Ctx { id, seq: 0 }, choice, self.rng)?;
        let mut w = Wire::short(CHALLENGE, k.code, id);
        w.payload = payload;
        let head = first_head(k.code, id, &w.payload);
        let i = self.add(Game::new(peer, id, 0, board, head, w.print(), self.now));
        self.out(i, w);
        Ok(())
    }

    /// Our move in game `i`.
    fn play(&mut self, i: usize, choice: &str) -> Result<(), &'static str> {
        let g = &mut self.store.games[i];
        if g.over() {
            return Err("The game is over");
        }
        let seq = u16::try_from(g.log.len()).map_err(|_| "The game is too long")?;
        let mut w = Wire::short(PLAY, g.board.code(), g.id);
        w.seq = seq;
        w.prev.copy_from_slice(&g.head[..PREV]);
        let (id, me) = (g.id, g.me);
        let rules = g.board.rules().ok_or("The game is over")?;
        if rules.turn() != Some(me) {
            return Err("It is not your turn");
        }
        w.payload = rules.compose(Ctx { id, seq }, me, choice, self.rng)?;
        g.head = next_head(&g.head, seq, &w.payload);
        g.log.push(w.print());
        g.warning = None;
        self.out(i, w);
        Ok(())
    }

    /// Gives up, says no or takes a challenge back.
    fn stop(&mut self, i: usize) -> Result<(), &'static str> {
        let g = &mut self.store.games[i];
        if g.over() {
            return Err("The game is over");
        }
        let (end, kind) = match (g.unanswered(), g.me) {
            (true, 1) => (End::Declined, DECLINE),
            (true, _) => (End::Cancelled, RESIGN),
            (false, me) => (End::GaveUp(me), RESIGN),
        };
        g.end = Some(end);
        let w = Wire::short(kind, g.board.code(), g.id);
        self.out(i, w);
        Ok(())
    }

    /// The other side asked, or does not know that the game ended: our latest
    /// message once more.
    fn answer(&mut self, i: usize, ts: u64) {
        let g = &mut self.store.games[i];
        if ts < g.answered + ANSWER_EVERY {
            return;
        }
        let Some(w) = g.mine.as_deref().and_then(Wire::decode) else { return };
        g.answered = ts;
        self.send.push((g.peer.clone(), message(&w, g.end == Some(End::Cancelled))));
        self.changed = true;
    }

    fn warn(&mut self, i: usize, what: &str) {
        let g = &mut self.store.games[i];
        if g.warning.as_deref() != Some(what) {
            g.warning = Some(what.into());
            self.changed = true;
        }
    }

    /// A message from `peer`, which the node has authenticated.
    fn receive(&mut self, peer: &str, w: Wire, ts: u64) {
        let found = self.find(peer, w.id);
        if w.kind == CHALLENGE {
            return self.receive_challenge(peer, w, found, ts);
        }
        let Some(i) = found else {
            // The end of a challenge may overtake the challenge itself.
            if w.kind != PLAY && ts + CHALLENGE_AGE >= self.now && self.store.games.iter().filter(|g| g.peer == peer && matches!(g.board, Board::Gone)).count() < 20 {
                let mut g = Game::new(peer, w.id, 1, Board::Gone, [0; 32], 0, self.now);
                g.end = Some(End::Cancelled);
                self.add(g);
            }
            return;
        };
        let g = &mut self.store.games[i];
        if g.board.code() != w.game || g.end == Some(End::Elsewhere) {
            return;
        }
        let them = 1 - g.me;
        if w.kind != PLAY {
            if g.over() {
                return;
            }
            g.end = Some(match (g.unanswered(), g.me) {
                (true, 0) => End::Declined,
                (true, _) => End::Cancelled,
                (false, _) => End::GaveUp(them),
            });
            g.updated = self.now;
            self.changed = true;
            return;
        }
        let seq = w.seq as usize;
        if seq < g.log.len() {
            if g.log[seq] != w.print() {
                return self.warn(i, "A message that does not match this game was ignored");
            }
            // A repeat. They ask for our answer: send it again, if it came
            // after the message they repeat.
            if w.nudge && (seq + 2 == g.log.len() || g.end.is_some()) {
                self.answer(i, ts);
            }
            return;
        }
        let i_ended_it = match g.end {
            Some(End::GaveUp(who)) => who == g.me,
            Some(End::Cancelled) => g.me == 0,
            Some(End::Declined) => g.me == 1,
            _ => false,
        };
        if i_ended_it {
            // They have not heard that it ended.
            return self.answer(i, ts);
        }
        if g.over() {
            return;
        }
        if seq > g.log.len() || w.prev != g.head[..PREV] {
            return self.warn(i, "A message that does not match this game was ignored");
        }
        let id = g.id;
        let Some(rules) = g.board.rules() else { return };
        if rules.turn() != Some(them) || rules.apply(Ctx { id, seq: w.seq }, them, &w.payload).is_err() {
            return self.warn(i, "A move that is not allowed was ignored");
        }
        g.head = next_head(&g.head, w.seq, &w.payload);
        g.log.push(w.print());
        g.warning = None;
        g.updated = self.now;
        self.changed = true;
        let me = g.me;
        if let Some(choice) = g.board.read().and_then(|r| r.forced(me)) {
            let _ = self.play(i, choice);
        }
    }

    fn receive_challenge(&mut self, peer: &str, w: Wire, found: Option<usize>, ts: u64) {
        if let Some(i) = found {
            let g = &self.store.games[i];
            if g.me == 1 && w.nudge && g.board.code() == w.game && g.log[0] == w.print() && g.log.len() <= 2 {
                self.answer(i, ts);
            }
            return;
        }
        if ts + CHALLENGE_AGE < self.now || self.open_invites(peer, 1) >= MAX_INVITES {
            return;
        }
        let Some(mut board) = Board::new(w.game) else { return };
        let Some(rules) = board.rules() else { return };
        if rules.opened(Ctx { id: w.id, seq: 0 }, &w.payload).is_err() {
            return;
        }
        let head = first_head(w.game, w.id, &w.payload);
        self.add(Game::new(peer, w.id, 1, board, head, w.print(), self.now));
    }

    /// A message we sent ourselves, seen again. One these games did not make
    /// means another screen or device of ours plays the game.
    fn receive_own(&mut self, peer: &str, w: Wire) {
        let Some(i) = self.find(peer, w.id) else { return };
        let g = &mut self.store.games[i];
        if g.over() || g.board.code() != w.game {
            return;
        }
        let ours = match w.kind {
            PLAY => (w.seq as usize) < g.log.len() && g.log[w.seq as usize] == w.print(),
            CHALLENGE => true,
            _ => false,
        };
        if !ours {
            g.end = Some(End::Elsewhere);
            g.updated = self.now;
            self.changed = true;
        }
    }

    fn request(&mut self, r: &Request) -> Result<(), &'static str> {
        if r.op == "list" {
            return Ok(());
        }
        let peer = r.peer.to_ascii_lowercase();
        if peer.len() != 32 || !peer.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err("Unknown contact");
        }
        match r.op.as_str() {
            "challenge" => return self.challenge(&peer, &r.game, &r.choice),
            "receive" => {
                if let Some(w) = parse_text(&r.text) {
                    self.rehome(&peer, w.id, &r.same);
                    if r.outgoing {
                        self.receive_own(&peer, w);
                    } else {
                        self.receive(&peer, w, if r.ts == 0 { self.now } else { r.ts });
                    }
                }
                return Ok(());
            }
            _ => {}
        }
        let id = u32::from_str_radix(&r.id, 16).map_err(|_| "Unknown game")?;
        let i = self.find(&peer, id).ok_or("Unknown game")?;
        match r.op.as_str() {
            "move" => self.play(i, &r.choice),
            "preview" => {
                let g = &self.store.games[i];
                let rules = g.board.read().filter(|_| !g.over()).ok_or("The game is over")?;
                self.preview = Some(rules.preview(g.me, &r.choice).ok_or("That move is not allowed")?);
                Ok(())
            }
            "decline" | "resign" => self.stop(i),
            "again" => {
                let g = &self.store.games[i];
                let mut w = g.mine.as_deref().and_then(Wire::decode).ok_or("Nothing to send again")?;
                w.nudge = true;
                self.send.push((g.peer.clone(), message(&w, g.end == Some(End::Cancelled))));
                Ok(())
            }
            "remove" => {
                if !self.store.games[i].over() {
                    return Err("Give up first");
                }
                // Remembered as gone, so that a history cannot bring it back.
                self.store.games[i].board = Board::Gone;
                self.changed = true;
                Ok(())
            }
            _ => Err("Unknown request"),
        }
    }
}

/// What [`handle`] gives back.
pub struct Handled {
    /// The games to save, when they changed. Save before sending.
    pub store: Option<String>,
    /// JSON: `{ok, error?, send: [{peer, text}], games: [...], catalog: [...]}`
    /// and, for "preview", `preview`: the board with those parts of a move.
    pub response: String,
}

/// One request against the saved games (`""` the first time). `rng` must be a
/// cryptographic random source.
pub fn handle(store: &str, request: &str, rng: &mut dyn FnMut(&mut [u8])) -> Handled {
    let fail = |e: &str| Handled { store: None, response: json!({ "ok": false, "error": e, "send": [] }).to_string() };
    let Ok(request) = serde_json::from_str::<Request>(request) else { return fail("Not a valid request") };
    let store: Store = if store.trim().is_empty() {
        Store::default()
    } else {
        match serde_json::from_str(store) {
            Ok(s) => s,
            // Never write over games that cannot be read.
            Err(_) => return fail("The saved games cannot be read"),
        }
    };
    let mut run = Run { store, send: Vec::new(), changed: false, preview: None, rng, now: request.now };
    let result = run.request(&request);
    let mut games: Vec<&Game> = run.store.games.iter().collect();
    games.sort_by_key(|g| std::cmp::Reverse(g.updated));
    let catalog: Vec<Value> = KINDS.iter().map(|k| {
        let mut c = json!({ "game": k.key, "name": k.name, "rules": k.rules, "first_choice": k.first_choice });
        if k.key == "words" {
            c["choices"] = word_languages().iter().map(|(key, name)| json!({ "key": key, "name": name })).collect();
        }
        c
    }).collect();
    let mut response = json!({
        "ok": result.is_ok(),
        "send": run.send.iter().map(|(p, t)| json!({ "peer": p, "text": t })).collect::<Vec<_>>(),
        "games": games.iter().filter_map(|g| g.view()).collect::<Vec<_>>(),
        "catalog": catalog,
    });
    if let Err(e) = result {
        response["error"] = e.into();
    }
    if let Some(p) = run.preview {
        response["preview"] = p;
    }
    Handled {
        store: run.changed.then(|| serde_json::to_string(&run.store).unwrap_or_default()),
        response: response.to_string(),
    }
}
