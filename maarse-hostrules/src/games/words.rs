//! A word tile game on a small board (13 x 13) with its own premium squares.
//! Each player has their OWN bag of tiles, so nobody can learn the other's
//! tiles from a shared bag. The letters and their values are data
//! (`data/words/letters.json`); the word lists are loaded from files
//! ([`set_word_list`]), one word per line.
//!
//! Hidden tiles and honesty. A player's tiles are drawn from a secret seed
//! and one value of the other player's hash chain (`fair.rs`) that did not
//! exist when the seed was fixed, so nobody can pick their own tiles and nobody
//! else can know them. The host checks every move it can see: the board, the
//! words, the score, that no tile is played more often than the bag holds. It
//! cannot see the other's rack, so the rest is checked at the end: when a
//! player goes out or six turns in a row score nothing, that player's move
//! carries their seed; the other player answers with theirs ("reveal", played
//! at once). Everybody then replays the other's whole game from the seed: the
//! seed must match the first chain value sent at the start, and every tile
//! played or swapped must have been in the rack at that time. A move that fails
//! this is ignored (the game stops; giving up is always possible). Until then,
//! a cheater cannot be seen, but also gains nothing a reveal would not undo.
//!
//! ```text
//! challenge   language, word list fingerprint, challenger's anchor C0
//! accept      the other's anchor D0 and first value D1    (C's tiles: seed + D1)
//! move        a chain value, an action byte, the action   (the other's tiles come
//!                                                          with C's first move: seed + C1)
//! ```
//!
//! Action byte: 0 pass, 1 swap (count), 2 play (count, then position and letter
//! per tile; letter | 0x80 for a blank), 3 reveal. Bit 0x80: the seed and the
//! kinds swapped so far follow.
//!
//! Choices (text): `r.c.L` tiles joined by `,` (`L*` for a blank used as L),
//! `swap:ABC` (`?` is a blank), `pass`, `accept`, `reveal`.

use super::{Ctx, Rules, fair};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::sync::{Arc, OnceLock, RwLock};

pub const SIZE: usize = 13;
const CELLS: usize = SIZE * SIZE;
const CENTRE: usize = CELLS / 2;
const RACK: usize = 7;
/// For playing all seven tiles in one move.
const BONUS: i32 = 40;
/// Turns in a row without points that end the game.
const SCORELESS: u8 = 6;
/// Swapping needs at least this many tiles left in the bag.
const SWAP_MIN: u16 = RACK as u16;
const BLANK_FLAG: u8 = 0x80;
const REVEAL_FLAG: u8 = 0x80;
const PASS: u8 = 0;
const SWAP: u8 = 1;
const PLAY: u8 = 2;
const REVEAL: u8 = 3;

/// One quarter of the premium squares, from the corner (row 0, column 0) to
/// the middle row and column. D/T: double/triple word, d/t: double/triple
/// letter. The middle square is a double word.
const QUARTER: [&str; 7] = ["T..d..t", ".D..t..", "..d..d.", "d..D..d", ".t..d..", "..d..t.", "t..d..D"];

fn premium(pos: usize) -> u8 {
    let fold = |x: usize| if x > SIZE / 2 { SIZE - 1 - x } else { x };
    QUARTER[fold(pos / SIZE)].as_bytes()[fold(pos % SIZE)]
}

// ---------- languages (data) and word lists (files) ----------

struct Lang {
    code: u8,
    key: String,
    name: String,
    letters: Vec<char>,
    values: Vec<u8>,
    /// Tiles per kind in one bag; the last kind is the blank.
    counts: Vec<u16>,
}

impl Lang {
    fn blank(&self) -> u8 {
        self.letters.len() as u8
    }
    fn value(&self, kind: u8) -> i32 {
        self.values.get(kind as usize).map_or(0, |v| *v as i32)
    }
    fn index(&self, c: char) -> Option<u8> {
        self.letters.iter().position(|l| *l == c.to_uppercase().next().unwrap_or(c)).map(|i| i as u8)
    }
}

fn langs() -> &'static [Lang] {
    static L: OnceLock<Vec<Lang>> = OnceLock::new();
    L.get_or_init(|| {
        let v: Value = serde_json::from_str(include_str!("../../data/words/letters.json")).unwrap_or_default();
        v["languages"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|l| {
                        let rows = l["letters"].as_array().cloned().unwrap_or_default();
                        let mut counts: Vec<u16> = rows.iter().map(|r| r[2].as_u64().unwrap_or(0) as u16).collect();
                        counts.push(l["blanks"].as_u64().unwrap_or(0) as u16);
                        Lang {
                            code: l["code"].as_u64().unwrap_or(0) as u8,
                            key: l["key"].as_str().unwrap_or("").into(),
                            name: l["name"].as_str().unwrap_or("").into(),
                            letters: rows.iter().filter_map(|r| r[0].as_str()?.chars().next()).collect(),
                            values: rows.iter().map(|r| r[1].as_u64().unwrap_or(0) as u8).collect(),
                            counts,
                        }
                    })
                    .collect()
            })
            .unwrap_or_default()
    })
}

fn lang_by_code(code: u8) -> Option<&'static Lang> {
    langs().iter().find(|l| l.code == code)
}

/// The words of one language and a short fingerprint of the whole list, so
/// that two players can see whether they use the same one.
pub struct List {
    words: HashSet<String>,
    fp: [u8; 4],
}

static LISTS: RwLock<Vec<(String, Arc<List>)>> = RwLock::new(Vec::new());

fn parse_list(lang: &Lang, text: &str) -> List {
    let mut words: Vec<String> = text
        .lines()
        .map(|l| l.trim().to_uppercase())
        .filter(|w| !w.starts_with('#') && w.chars().count() >= 2 && w.chars().count() <= SIZE && w.chars().all(|c| lang.letters.contains(&c)))
        .collect();
    words.sort();
    words.dedup();
    let mut h = Sha256::new();
    for w in &words {
        h.update(w.as_bytes());
        h.update([b'\n']);
    }
    List { fp: h.finalize()[..4].try_into().unwrap(), words: words.into_iter().collect() }
}

/// Loads the word list of a language (`da`, `en`, ...): one word per line.
/// Returns the number of words used.
pub fn set_word_list(lang: &str, text: &str) -> Result<usize, &'static str> {
    let l = langs().iter().find(|l| l.key == lang).ok_or("Unknown language")?;
    let list = parse_list(l, text);
    let n = list.words.len();
    let mut all = LISTS.write().unwrap_or_else(|e| e.into_inner());
    all.retain(|(k, _)| k != lang);
    all.push((lang.into(), Arc::new(list)));
    Ok(n)
}

/// The fingerprint of the list now loaded for a language (what travels in a challenge).
pub fn word_list_fingerprint(lang: &str) -> Option<[u8; 4]> {
    let l = langs().iter().find(|l| l.key == lang)?;
    list_for(l).map(|x| x.fp)
}

fn list_for(l: &Lang) -> Option<Arc<List>> {
    let all = LISTS.read().unwrap_or_else(|e| e.into_inner());
    if let Some((_, x)) = all.iter().find(|(k, _)| *k == l.key) {
        return Some(x.clone());
    }
    if l.key == "test" {
        static T: OnceLock<Arc<List>> = OnceLock::new();
        return Some(T.get_or_init(|| Arc::new(parse_list(l, include_str!("../../data/words/test-words.txt")))).clone());
    }
    None
}

/// Languages that can be played now: (key, name).
pub fn languages() -> Vec<(String, String)> {
    langs().iter().filter(|l| list_for(l).is_some()).map(|l| (l.key.clone(), l.name.clone())).collect()
}

// ---------- the board and the scoring ----------

/// A cell: 0 empty, else 1 + letter, plus 0x40 for a blank.
type Cell = u8;
const BLANK_CELL: u8 = 0x40;
/// (position, letter, blank)
type Put = (usize, u8, bool);

fn letter_of(c: Cell) -> u8 {
    (c & !BLANK_CELL) - 1
}

struct Problem {
    msg: &'static str,
    word: Option<String>,
}

fn bad(msg: &'static str) -> Problem {
    Problem { msg, word: None }
}

struct Eval {
    points: i32,
    words: Vec<(String, i32)>,
}

/// The run of tiles through `pos` along (dr, dc): (start, length).
fn run(b: &[Cell], pos: usize, vertical: bool) -> (usize, usize) {
    let step = if vertical { SIZE } else { 1 };
    let (mut start, mut len) = (pos, 1);
    let at_start = |p: usize| if vertical { p < SIZE } else { p % SIZE == 0 };
    let at_end = |p: usize| if vertical { p + SIZE >= CELLS } else { p % SIZE == SIZE - 1 };
    while !at_start(start) && b[start - step] != 0 {
        start -= step;
        len += 1;
    }
    let mut end = pos;
    while !at_end(end) && b[end + step] != 0 {
        end += step;
        len += 1;
    }
    (start, len)
}

/// Checks and scores putting `put` on `board` (the move is not applied).
fn evaluate(lang: &Lang, list: &List, board: &[Cell], put: &[Put]) -> Result<Eval, Problem> {
    if put.is_empty() || put.len() > RACK {
        return Err(bad("Place one to seven tiles"));
    }
    let mut b = board.to_vec();
    for &(pos, letter, blank) in put {
        if pos >= CELLS || b[pos] != 0 || letter as usize >= lang.letters.len() {
            return Err(bad("A tile is not on a free square"));
        }
        b[pos] = letter + 1 + if blank { BLANK_CELL } else { 0 };
    }
    let first = board.iter().all(|c| *c == 0);
    let (r0, c0) = (put[0].0 / SIZE, put[0].0 % SIZE);
    let row = put.iter().all(|p| p.0 / SIZE == r0);
    let col = put.iter().all(|p| p.0 % SIZE == c0);
    if !row && !col {
        return Err(bad("Place the tiles in one row or one column"));
    }
    if put.len() > 1 {
        let ps: Vec<usize> = put.iter().map(|p| p.0).collect();
        let (lo, hi) = (*ps.iter().min().unwrap(), *ps.iter().max().unwrap());
        let step = if row { 1 } else { SIZE };
        if (lo..=hi).step_by(step).any(|p| b[p] == 0) {
            return Err(bad("The tiles must make one word without gaps"));
        }
    }
    if first && !put.iter().any(|p| p.0 == CENTRE) {
        return Err(bad("The first word must cover the middle square"));
    }
    let is_new = |p: usize| put.iter().any(|x| x.0 == p);
    // Every run of two or more tiles that holds a new tile.
    let mut runs: Vec<(usize, usize, bool)> = Vec::new();
    for &(pos, ..) in put {
        for vertical in [false, true] {
            let (s, n) = run(&b, pos, vertical);
            if n >= 2 && !runs.contains(&(s, n, vertical)) {
                runs.push((s, n, vertical));
            }
        }
    }
    if runs.is_empty() {
        return Err(bad("A word has at least two letters"));
    }
    let mut words = Vec::new();
    let mut total = 0;
    let mut touches = first;
    for (s, n, vertical) in runs {
        let step = if vertical { SIZE } else { 1 };
        let (mut text, mut sum, mut mult) = (String::new(), 0, 1);
        for p in (0..n).map(|i| s + i * step) {
            let c = b[p];
            text.push(lang.letters[letter_of(c) as usize]);
            let v = if c & BLANK_CELL != 0 { 0 } else { lang.value(letter_of(c)) };
            let m = if is_new(p) {
                match premium(p) {
                    b'd' => 2,
                    b't' => 3,
                    b'D' => {
                        mult *= 2;
                        1
                    }
                    b'T' => {
                        mult *= 3;
                        1
                    }
                    _ => 1,
                }
            } else {
                touches = true;
                1
            };
            sum += v * m;
        }
        if !list.words.contains(&text) {
            return Err(Problem { msg: "A word is not in the word list", word: Some(text) });
        }
        total += sum * mult;
        words.push((text, sum * mult));
    }
    if !touches {
        return Err(bad("The word must touch the tiles on the board"));
    }
    if put.len() == RACK {
        total += BONUS;
    }
    Ok(Eval { points: total, words })
}

// ---------- the bags ----------

type Link = fair::Link;

/// Draws `n` tiles from `bag` into `rack`. The tiles are decided by the owner's
/// secret, the draw's number and a value of the other's chain.
fn draw(seed: &[u8; 32], id: u32, p: u8, event: usize, v: &Link, bag: &mut [u16], rack: &mut Vec<u8>, n: usize) {
    let key: [u8; 32] = Sha256::new().chain_update(b"maarse-words bag").chain_update(seed).finalize().into();
    let mut s = fair::Stream::new(&[b"words", &id.to_le_bytes(), &[p], &(event as u16).to_le_bytes(), &key, v]);
    for _ in 0..n {
        let total: u16 = bag.iter().sum();
        if total == 0 {
            return;
        }
        let mut k = s.below(total);
        for (kind, c) in bag.iter_mut().enumerate() {
            if k < *c {
                *c -= 1;
                rack.push(kind as u8);
                break;
            }
            k -= *c;
        }
    }
}

fn take(rack: &mut Vec<u8>, kinds: &[u8]) -> bool {
    for k in kinds {
        match rack.iter().position(|r| r == k) {
            Some(i) => {
                rack.remove(i);
            }
            None => return false,
        }
    }
    true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum Act {
    /// The kinds played (a blank is the blank kind).
    Play(Vec<u8>),
    Pass,
    Swap(u8),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Last {
    by: u8,
    /// "play", "pass" or "swap".
    kind: String,
    cells: Vec<usize>,
    words: Vec<(String, i32)>,
    points: i32,
    count: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Words {
    me: u8,
    id: u32,
    lang: u8,
    fp: [u8; 4],
    /// Our list is missing or differs from the challenger's.
    mismatch: bool,
    seed: Option<[u8; 32]>,
    sent: u16,
    theirs: Link,
    anchors: [Link; 2],
    accepted: bool,
    to_move: u8,
    board: Vec<Cell>,
    score: [i32; 2],
    /// Our tiles (kinds) and the tiles left in our bag, by kind.
    rack: Vec<u8>,
    bag: Vec<u16>,
    /// Tiles in each rack and bag, known to both.
    rl: [u8; 2],
    bagn: [u16; 2],
    /// For each player, the value of the other's chain used at each draw.
    ev: [Vec<Link>; 2],
    acts: [Vec<Act>; 2],
    /// The kinds we have swapped away, in order (for our reveal).
    swaps: Vec<u8>,
    scoreless: u8,
    ending: Option<u8>,
    /// Each player's tiles left at the end, when revealed.
    fin: [Option<Vec<u8>>; 2],
    result: Option<Option<u8>>,
    left: [i32; 2],
    last: Option<Last>,
}

impl Default for Words {
    fn default() -> Self {
        Words {
            me: 1,
            id: 0,
            lang: 0,
            fp: [0; 4],
            mismatch: false,
            seed: None,
            sent: 0,
            theirs: [0; fair::LINK],
            anchors: [[0; fair::LINK]; 2],
            accepted: false,
            to_move: 1,
            board: vec![0; CELLS],
            score: [0; 2],
            rack: Vec::new(),
            bag: Vec::new(),
            rl: [0; 2],
            bagn: [0; 2],
            ev: [Vec::new(), Vec::new()],
            acts: [Vec::new(), Vec::new()],
            swaps: Vec::new(),
            scoreless: 0,
            ending: None,
            fin: [None, None],
            result: None,
            left: [0; 2],
            last: None,
        }
    }
}

fn seed32(rng: &mut dyn FnMut(&mut [u8])) -> [u8; 32] {
    let mut s = [0; 32];
    rng(&mut s);
    s
}

fn link_of(v: &[u8]) -> Result<Link, &'static str> {
    v.try_into().map_err(|_| "Not a valid move")
}

/// What a message holds.
enum Do {
    Pass,
    Swap(Vec<u8>),
    Play(Vec<Put>),
    Reveal,
}

impl Words {
    fn lang(&self) -> Result<&'static Lang, &'static str> {
        lang_by_code(self.lang).ok_or("Unknown language")
    }

    fn value(&self, n: u16) -> Result<Link, &'static str> {
        self.seed.and_then(|s| fair::link(&s, n)).ok_or("The game is too long")
    }

    fn total(&self) -> u16 {
        self.lang().map_or(0, |l| l.counts.iter().sum())
    }

    /// Public effect of the draws of player `p` after an action.
    fn refill(&mut self, p: u8) -> usize {
        let n = (RACK - self.rl[p as usize] as usize).min(self.bagn[p as usize] as usize);
        self.rl[p as usize] += n as u8;
        self.bagn[p as usize] -= n as u16;
        n
    }

    /// Public effects of an action by `p`.
    fn after(&mut self, p: u8, act: Act, points: i32) {
        let u = p as usize;
        let mut give_back = 0;
        match &act {
            Act::Play(k) => self.rl[u] -= k.len() as u8,
            Act::Swap(c) => {
                self.rl[u] -= c;
                give_back = *c as u16;
            }
            Act::Pass => {}
        }
        self.refill(p);
        self.bagn[u] += give_back;
        self.score[u] += points;
        self.scoreless = if matches!(act, Act::Play(_)) { 0 } else { self.scoreless + 1 };
        self.acts[u].push(act);
        self.to_move = 1 - p;
        if (self.rl[u] == 0 && self.bagn[u] == 0) || self.scoreless >= SCORELESS {
            self.ending = Some(p);
        }
    }

    fn put_kinds(&self, put: &[Put]) -> Result<Vec<u8>, &'static str> {
        let blank = self.lang()?.blank();
        Ok(put.iter().map(|p| if p.2 { blank } else { p.1 }).collect())
    }

    fn apply_put(&mut self, put: &[Put]) {
        for &(pos, letter, blank) in put {
            self.board[pos] = letter + 1 + if blank { BLANK_CELL } else { 0 };
        }
    }

    /// Reads the text of a choice.
    fn parse(&self, choice: &str) -> Result<Do, &'static str> {
        let lang = self.lang()?;
        let bad = "That move is not allowed";
        match choice {
            "pass" => return Ok(Do::Pass),
            "reveal" => return Ok(Do::Reveal),
            _ => {}
        }
        if let Some(rest) = choice.strip_prefix("swap:") {
            let kinds: Option<Vec<u8>> = rest.chars().map(|c| if c == '?' { Some(lang.blank()) } else { lang.index(c) }).collect();
            return kinds.filter(|k| !k.is_empty() && k.len() <= RACK).map(Do::Swap).ok_or(bad);
        }
        let put: Option<Vec<Put>> = choice
            .split(',')
            .map(|s| {
                let mut it = s.split('.');
                let (r, c, l) = (it.next()?.parse::<usize>().ok()?, it.next()?.parse::<usize>().ok()?, it.next()?);
                let (l, blank) = l.strip_suffix('*').map_or((l, false), |x| (x, true));
                let mut chars = l.chars();
                let letter = lang.index(chars.next()?)?;
                (chars.next().is_none() && r < SIZE && c < SIZE && it.next().is_none()).then_some((r * SIZE + c, letter, blank))
            })
            .collect();
        put.filter(|p| !p.is_empty() && p.len() <= RACK).map(Do::Play).ok_or(bad)
    }

    /// Replays the whole game of `p` from their seed. The tiles they have left.
    fn replay(&self, p: u8, seed: &[u8; 32], swaps: &[u8]) -> Result<Vec<u8>, &'static str> {
        let lang = self.lang()?;
        let u = p as usize;
        if fair::link(seed, 0) != Some(self.anchors[u]) || self.ev[u].len() != self.acts[u].len() + 1 {
            return Err("Not a valid move");
        }
        let (mut bag, mut rack, mut swapped) = (lang.counts.clone(), Vec::new(), swaps);
        draw(seed, self.id, p, 0, &self.ev[u][0], &mut bag, &mut rack, RACK);
        for (j, act) in self.acts[u].iter().enumerate() {
            let mut back = Vec::new();
            match act {
                Act::Play(kinds) => {
                    if !take(&mut rack, kinds) {
                        return Err("Not a valid move");
                    }
                }
                Act::Pass => {}
                Act::Swap(c) => {
                    let (now, rest) = swapped.split_at_checked(*c as usize).ok_or("Not a valid move")?;
                    if !take(&mut rack, now) {
                        return Err("Not a valid move");
                    }
                    back = now.to_vec();
                    swapped = rest;
                }
            }
            let n = RACK - rack.len();
            draw(seed, self.id, p, j + 1, &self.ev[u][j + 1], &mut bag, &mut rack, n);
            for k in back {
                bag[k as usize] += 1;
            }
        }
        if !swapped.is_empty() {
            return Err("Not a valid move");
        }
        Ok(rack)
    }

    /// Is the tile count of `p` still within what one bag holds?
    fn within_bag(&self, p: u8, extra: &[u8]) -> bool {
        let Ok(lang) = self.lang() else { return false };
        let mut used = vec![0u16; lang.counts.len()];
        for a in &self.acts[p as usize] {
            if let Act::Play(k) = a {
                k.iter().for_each(|x| used[*x as usize] += 1);
            }
        }
        extra.iter().for_each(|x| used[*x as usize] += 1);
        used.iter().zip(&lang.counts).all(|(u, c)| u <= c)
    }

    fn finish(&mut self) {
        let Ok(lang) = self.lang() else { return };
        let (Some(a), Some(b)) = (&self.fin[0], &self.fin[1]) else { return };
        let pen = |r: &Vec<u8>| r.iter().map(|k| lang.value(*k)).sum::<i32>();
        let (pa, pb) = (pen(a), pen(b));
        self.left = [pa, pb];
        self.score[0] -= pa;
        self.score[1] -= pb;
        // The player who went out also gets what the other has left.
        if let Some(t) = self.ending.filter(|t| self.rl[*t as usize] == 0 && self.bagn[*t as usize] == 0) {
            self.score[t as usize] += self.left[1 - t as usize];
        }
        self.result = Some(match self.score[0].cmp(&self.score[1]) {
            std::cmp::Ordering::Greater => Some(0),
            std::cmp::Ordering::Less => Some(1),
            std::cmp::Ordering::Equal => None,
        });
    }

    fn reveal_bytes(&self) -> Result<Vec<u8>, &'static str> {
        let mut v = self.seed.ok_or("The game is too long")?.to_vec();
        v.extend(&self.swaps);
        Ok(v)
    }

    fn make_last(&self, by: u8, act: &Act, cells: Vec<usize>, ev: Option<&Eval>) -> Last {
        let (kind, count) = match act {
            Act::Play(k) => ("play", k.len() as u8),
            Act::Pass => ("pass", 0),
            Act::Swap(c) => ("swap", *c),
        };
        Last { by, kind: kind.into(), cells, words: ev.map(|e| e.words.clone()).unwrap_or_default(), points: ev.map_or(0, |e| e.points), count }
    }

    /// The board seen from `me`, with the tiles of `put` on it when given.
    fn picture(&self, me: u8, put: &[Put], eval: Option<&Eval>, problem: Option<&Problem>) -> Value {
        let lang = self.lang().ok();
        let letters = lang.map(|l| l.letters.clone()).unwrap_or_default();
        let mut cells: Vec<String> = self
            .board
            .iter()
            .map(|c| match *c {
                0 => String::new(),
                c => {
                    let l = letters.get(letter_of(c) as usize).copied().unwrap_or('?');
                    if c & BLANK_CELL != 0 { l.to_lowercase().to_string() } else { l.to_string() }
                }
            })
            .collect();
        for &(pos, letter, blank) in put {
            let l = letters.get(letter as usize).copied().unwrap_or('?');
            cells[pos] = if blank { l.to_lowercase().to_string() } else { l.to_string() };
        }
        let values: serde_json::Map<String, Value> = lang
            .map(|l| l.letters.iter().zip(&l.values).map(|(c, v)| (c.to_string(), json!(v))).collect())
            .unwrap_or_default();
        let mine = me as usize;
        let rack: Vec<String> = self.rack.iter().map(|k| letters.get(*k as usize).map_or("?".to_string(), |c| c.to_string())).collect();
        let prem: String = (0..CELLS).map(|p| premium(p) as char).collect();
        let last = self.last.as_ref().map(|l| json!({ "mine": l.by == me, "kind": l.kind, "cells": l.cells, "words": l.words, "points": l.points, "count": l.count }));
        let finished = self.result.is_some();
        json!({
            "size": SIZE,
            "premium": prem,
            "cells": cells,
            "values": values,
            "rack": rack,
            "rack_n": self.rl[1 - mine],
            "bag": [self.bagn[mine], self.bagn[1 - mine]],
            "score": [self.score[mine], self.score[1 - mine]],
            "left": if finished { json!([self.left[mine], self.left[1 - mine]]) } else { Value::Null },
            "last": last,
            "lang": lang.map(|l| l.name.clone()),
            "accept": !self.accepted && me == 1 && !self.mismatch,
            "mismatch": self.mismatch,
            "waiting_tiles": self.accepted && self.rack.is_empty() && self.rl[mine] == 0,
            "ending": self.ending.is_some(),
            "can_swap": self.bagn[mine] >= SWAP_MIN,
            "scoreless": self.scoreless,
            "placed": put.iter().map(|p| p.0).collect::<Vec<_>>(),
            "points": eval.map(|e| e.points),
            "words": eval.map(|e| e.words.iter().map(|w| json!({ "word": w.0, "points": w.1 })).collect::<Vec<_>>()),
            "valid": eval.is_some(),
            "problem": problem.map(|p| match &p.word { Some(w) => format!("{}: {w}", p.msg), None => p.msg.to_string() }),
        })
    }

    /// Checks our own tiles for a play; the kinds used.
    fn own_play(&self, me: u8, put: &[Put]) -> Result<(Eval, Vec<u8>), Problem> {
        let lang = self.lang().map_err(bad)?;
        let list = list_for(lang).ok_or(bad("There is no word list for this language"))?;
        if self.mismatch {
            return Err(bad("Your word list is not the same as your friend's"));
        }
        let kinds = self.put_kinds(put).map_err(bad)?;
        let mut rack = self.rack.clone();
        if me != self.me || !take(&mut rack, &kinds) {
            return Err(bad("You do not have those tiles"));
        }
        let ev = evaluate(lang, &list, &self.board, put)?;
        Ok((ev, kinds))
    }

    fn mine_to_move(&self, me: u8) -> bool {
        self.accepted && self.result.is_none() && self.to_move == me && self.ending.is_none()
    }

    /// The draw after our own action; `act` has been taken from the rack.
    fn draw_own(&mut self, back: &[u8]) -> Result<(), &'static str> {
        let seed = self.seed.ok_or("The game is too long")?;
        let event = self.ev[self.me as usize].len();
        let v = self.theirs;
        self.ev[self.me as usize].push(v);
        let n = (RACK - self.rack.len()).min(self.bag.iter().sum::<u16>() as usize);
        draw(&seed, self.id, self.me, event, &v, &mut self.bag, &mut self.rack, n);
        for k in back {
            self.bag[*k as usize] += 1;
        }
        Ok(())
    }

    fn finish_own_act(&mut self, me: u8, link: Link, body: Vec<u8>, op: u8) -> Result<Vec<u8>, &'static str> {
        let mut payload = link.to_vec();
        let ending = self.ending == Some(me);
        payload.push(op | if ending { REVEAL_FLAG } else { 0 });
        payload.extend(body);
        if ending {
            payload.extend(self.reveal_bytes()?);
            self.fin[me as usize] = Some(self.rack.clone());
        }
        self.sent += 1;
        Ok(payload)
    }
}

impl Rules for Words {
    fn open(&mut self, ctx: Ctx, choice: &str, rng: &mut dyn FnMut(&mut [u8])) -> Result<Vec<u8>, &'static str> {
        let lang = langs().iter().find(|l| l.key == choice).ok_or("Choose a language")?;
        let list = list_for(lang).ok_or("There is no word list for that language")?;
        self.me = 0;
        self.id = ctx.id;
        self.lang = lang.code;
        self.fp = list.fp;
        self.seed = Some(seed32(rng));
        self.bag = lang.counts.clone();
        self.bagn = [self.total(); 2];
        let anchor = self.value(0)?;
        self.anchors[0] = anchor;
        let mut payload = vec![lang.code];
        payload.extend(list.fp);
        payload.extend(anchor);
        Ok(payload)
    }

    fn opened(&mut self, ctx: Ctx, payload: &[u8]) -> Result<(), &'static str> {
        if payload.len() != 1 + 4 + fair::LINK {
            return Err("Not a valid challenge");
        }
        let lang = lang_by_code(payload[0]).ok_or("Not a valid challenge")?;
        self.me = 1;
        self.id = ctx.id;
        self.lang = lang.code;
        self.fp = payload[1..5].try_into().map_err(|_| "Not a valid challenge")?;
        self.mismatch = list_for(lang).is_none_or(|l| l.fp != self.fp);
        self.theirs = link_of(&payload[5..])?;
        self.anchors[0] = self.theirs;
        self.bagn = [self.total(); 2];
        Ok(())
    }

    fn turn(&self) -> Option<u8> {
        self.result.is_none().then_some(self.to_move)
    }

    fn outcome(&self) -> Option<Option<u8>> {
        self.result
    }

    fn compose(&mut self, _ctx: Ctx, me: u8, choice: &str, rng: &mut dyn FnMut(&mut [u8])) -> Result<Vec<u8>, &'static str> {
        if self.result.is_some() || self.to_move != me {
            return Err("It is not your turn");
        }
        if !self.accepted {
            if choice != "accept" {
                return Err("Accept the game first");
            }
            if self.mismatch {
                return Err("Your word list is not the same as your friend's");
            }
            let lang = self.lang()?;
            self.seed = Some(seed32(rng));
            self.bag = lang.counts.clone();
            let (d0, d1) = (self.value(0)?, self.value(1)?);
            self.anchors[1] = d0;
            self.sent = 1;
            self.accepted = true;
            self.to_move = 0;
            // The challenger's first tiles come from our value D1.
            self.ev[0].push(d1);
            self.rl[0] = RACK as u8;
            self.bagn[0] -= RACK as u16;
            return Ok([d0, d1].concat());
        }
        let mut n = self.clone();
        let out = n.compose_move(me, choice)?;
        *self = n;
        Ok(out)
    }

    fn apply(&mut self, ctx: Ctx, player: u8, payload: &[u8]) -> Result<(), &'static str> {
        if self.result.is_some() || self.to_move != player || player == self.me {
            return Err("It is not your turn");
        }
        let mut n = self.clone();
        n.apply_move(ctx, player, payload)?;
        *self = n;
        Ok(())
    }

    fn forced(&self, me: u8) -> Option<&'static str> {
        (self.ending.is_some_and(|t| t != me) && self.to_move == me && self.result.is_none() && self.fin[me as usize].is_none()).then_some("reveal")
    }

    fn view(&self, me: u8) -> Value {
        self.picture(me, &[], None, None)
    }

    fn preview(&self, me: u8, choice: &str) -> Option<Value> {
        match self.parse(choice).ok()? {
            Do::Play(put) => Some(match self.own_play(me, &put) {
                Ok((ev, _)) => self.picture(me, &put, Some(&ev), None),
                Err(p) => self.picture(me, &put, None, Some(&p)),
            }),
            Do::Swap(kinds) => {
                let mut rack = self.rack.clone();
                let ok = self.mine_to_move(me) && self.bagn[me as usize] >= SWAP_MIN && take(&mut rack, &kinds);
                let mut v = self.picture(me, &[], None, None);
                v["valid"] = ok.into();
                Some(v)
            }
            _ => None,
        }
    }
}

impl Words {
    fn compose_move(&mut self, me: u8, choice: &str) -> Result<Vec<u8>, &'static str> {
        let choice_do = self.parse(choice)?;
        let link = self.value(self.sent + 1)?;
        if let Do::Reveal = choice_do {
            if self.ending.is_none_or(|t| t == me) || self.fin[me as usize].is_some() {
                return Err("That move is not allowed");
            }
            let mut payload = link.to_vec();
            payload.push(REVEAL | REVEAL_FLAG);
            payload.extend(self.reveal_bytes()?);
            self.fin[me as usize] = Some(self.rack.clone());
            self.sent += 1;
            self.finish();
            return Ok(payload);
        }
        if self.ending.is_some() {
            return Err("The game is being counted");
        }
        if me == 0 && self.acts[0].is_empty() {
            // The challenged player's first tiles come from this move's value.
            self.ev[1].push(link);
            self.rl[1] = RACK as u8;
            self.bagn[1] -= RACK as u16;
        }
        match choice_do {
            Do::Pass => {
                self.draw_own(&[])?;
                self.after(me, Act::Pass, 0);
                self.last = Some(self.make_last(me, &Act::Pass, vec![], None));
                self.finish_own_act(me, link, vec![], PASS)
            }
            Do::Swap(kinds) => {
                if self.bagn[me as usize] < SWAP_MIN || !take(&mut self.rack, &kinds) {
                    return Err("That move is not allowed");
                }
                self.draw_own(&kinds)?;
                self.swaps.extend(&kinds);
                let act = Act::Swap(kinds.len() as u8);
                self.after(me, act.clone(), 0);
                self.last = Some(self.make_last(me, &act, vec![], None));
                self.finish_own_act(me, link, vec![kinds.len() as u8], SWAP)
            }
            Do::Play(put) => {
                let (ev, kinds) = self.own_play(me, &put).map_err(|p| p.msg)?;
                take(&mut self.rack, &kinds);
                self.apply_put(&put);
                self.draw_own(&[])?;
                let bonus_points = ev.points;
                let act = Act::Play(kinds);
                self.after(me, act.clone(), bonus_points);
                let cells = put.iter().map(|p| p.0).collect();
                self.last = Some(self.make_last(me, &act, cells, Some(&ev)));
                let mut body = vec![put.len() as u8];
                for &(pos, letter, blank) in &put {
                    body.extend([pos as u8, letter | if blank { BLANK_FLAG } else { 0 }]);
                }
                self.finish_own_act(me, link, body, PLAY)
            }
            Do::Reveal => unreachable!(),
        }
    }

    fn apply_move(&mut self, _ctx: Ctx, p: u8, payload: &[u8]) -> Result<(), &'static str> {
        let bad = "Not a valid move";
        let lang = self.lang()?;
        if !self.accepted {
            if payload.len() != 2 * fair::LINK {
                return Err(bad);
            }
            let (anchor, first) = (link_of(&payload[..fair::LINK])?, link_of(&payload[fair::LINK..])?);
            if !fair::follows(&anchor, &first) {
                return Err(bad);
            }
            self.anchors[1] = anchor;
            self.theirs = first;
            self.accepted = true;
            self.to_move = 0;
            // Our first tiles come from their value D1.
            let seed = self.seed.ok_or(bad)?;
            self.ev[0].push(first);
            draw(&seed, self.id, 0, 0, &first, &mut self.bag, &mut self.rack, RACK);
            self.rl[0] = RACK as u8;
            self.bagn[0] -= RACK as u16;
            return Ok(());
        }
        let (link, rest) = payload.split_at_checked(fair::LINK).ok_or(bad)?;
        let link = link_of(link)?;
        if !fair::follows(&self.theirs, &link) {
            return Err(bad);
        }
        let (&opbyte, mut body) = rest.split_first().ok_or(bad)?;
        let (op, with_seed) = (opbyte & !REVEAL_FLAG, opbyte & REVEAL_FLAG != 0);
        // The value we sent last decides their draw; the first move also gives
        // the challenged player their first tiles from the new value.
        let ours = self.value(self.sent)?;
        if op == REVEAL {
            if self.ending.is_none_or(|t| t == p) || !with_seed {
                return Err(bad);
            }
        } else if self.ending.is_some() {
            return Err(bad);
        }
        let first_of_game = self.acts[0].is_empty() && p == 0;
        let (act, points, put, eval, used) = match op {
            PASS => (Some(Act::Pass), 0, vec![], None, 0),
            SWAP => {
                let c = *body.first().ok_or(bad)?;
                if c == 0 || c as usize > RACK || self.bagn[p as usize] < SWAP_MIN {
                    return Err(bad);
                }
                (Some(Act::Swap(c)), 0, vec![], None, 1)
            }
            PLAY => {
                let n = *body.first().ok_or(bad)? as usize;
                if n == 0 || n > RACK {
                    return Err(bad);
                }
                let tiles = body.get(1..1 + 2 * n).ok_or(bad)?;
                let put: Vec<Put> = tiles.chunks(2).map(|c| (c[0] as usize, c[1] & !BLANK_FLAG, c[1] & BLANK_FLAG != 0)).collect();
                let list = list_for(lang).ok_or("There is no word list for this language")?;
                let kinds = self.put_kinds(&put)?;
                if !self.within_bag(p, &kinds) {
                    return Err(bad);
                }
                let ev = evaluate(lang, &list, &self.board, &put).map_err(|p| p.msg)?;
                (Some(Act::Play(kinds)), ev.points, put, Some(ev), 1 + 2 * n)
            }
            REVEAL => (None, 0, vec![], None, 0),
            _ => return Err(bad),
        };
        body = &body[used..];
        let u = p as usize;
        if first_of_game {
            // The challenged player's first tiles come from this move's value.
            self.ev[1].push(link);
            self.rl[1] = RACK as u8;
            self.bagn[1] -= RACK as u16;
            let seed = self.seed.ok_or(bad)?;
            draw(&seed, self.id, 1, 0, &link, &mut self.bag, &mut self.rack, RACK);
        }
        self.theirs = link;
        if let Some(act) = act {
            self.apply_put(&put);
            self.ev[u].push(ours);
            let cells: Vec<usize> = put.iter().map(|x| x.0).collect();
            self.after(p, act.clone(), points);
            self.last = Some(self.make_last(p, &act, cells, eval.as_ref()));
            if (self.ending == Some(p)) != with_seed {
                return Err(bad);
            }
        }
        if with_seed {
            let seed: [u8; 32] = body.get(..32).ok_or(bad)?.try_into().map_err(|_| bad)?;
            let rack = self.replay(p, &seed, &body[32..])?;
            self.fin[u] = Some(rack);
            self.finish();
        } else if !body.is_empty() {
            return Err(bad);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
