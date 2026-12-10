//! Backgammon without a doubling cube. The dice come from both players' hash
//! chains (`fair.rs`): the dice of a turn mix the roller's next, still unsent
//! value with the other player's last sent value.
//!
//! ```text
//! challenge   challenger's anchor C0
//! accept      the other anchor D0 and first value D1     dice of turn 1: C1 + D1
//! challenger  C1 and the checkers moved                  dice of turn 2: D2 + C1
//! challenged  D2 and the checkers moved                  dice of turn 3: C2 + D2
//! ```
//!
//! The challenger moves first, and the very first roll is never a double. A
//! move is the 16-byte value and one byte per checker step (from × 8 + die);
//! a turn without a legal step is the value alone and is sent by itself.
//!
//! Points are counted from the mover's side: 24 down to 1 (home is 1-6),
//! 25 the bar, 0 off the board.

use super::{Ctx, Rules, fair};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const BAR: u8 = 25;
const OFF: u8 = 0;
const CHECKERS: u8 = 15;

/// Checkers of one player by point, from that player's own side.
type Side = [u8; 26];
type Pts = [Side; 2];
/// (from, die)
type Step = (u8, u8);

fn start() -> Side {
    let mut s = [0; 26];
    (s[24], s[13], s[8], s[6]) = (2, 5, 3, 5);
    s
}

fn target(from: u8, die: u8) -> u8 {
    from.saturating_sub(die)
}

/// One checker moved by one die, if the rules allow it.
fn single(pts: &Pts, p: usize, (from, die): Step) -> Option<Pts> {
    let mine = &pts[p];
    if !(1..=6).contains(&die) || from == OFF || from > BAR || mine[from as usize] == 0 || (mine[BAR as usize] > 0 && from != BAR) {
        return None;
    }
    let to = target(from, die);
    let mut n = *pts;
    if to == OFF {
        // Bearing off: everything home; a larger die than needed only for the
        // checker farthest back.
        if mine[7..].iter().any(|c| *c > 0) || (from < die && mine[from as usize + 1..=6].iter().any(|c| *c > 0)) {
            return None;
        }
    } else {
        let there = (BAR - to) as usize;
        match pts[1 - p][there] {
            0 => {}
            1 => {
                n[1 - p][there] = 0;
                n[1 - p][BAR as usize] += 1;
            }
            _ => return None,
        }
    }
    n[p][from as usize] -= 1;
    n[p][to as usize] += 1;
    Some(n)
}

fn won(pts: &Pts, p: usize) -> bool {
    pts[p][OFF as usize] == CHECKERS
}

fn without(dice: &[u8], i: usize) -> Vec<u8> {
    let mut v = dice.to_vec();
    v.remove(i);
    v
}

/// Every single step with one of these dice: (die's place, step, result).
fn singles<'a>(pts: &'a Pts, p: usize, dice: &'a [u8]) -> impl Iterator<Item = (usize, Step, Pts)> + 'a {
    dice.iter()
        .enumerate()
        .filter(|(i, d)| !dice[..*i].contains(d))
        .flat_map(move |(i, &d)| (1..=BAR).rev().filter_map(move |from| single(pts, p, (from, d)).map(|n| (i, (from, d), n))))
}

/// How many of the dice can be used from here. A turn that wins the game
/// counts as using all of them.
fn best(pts: &Pts, p: usize, dice: &[u8]) -> usize {
    if won(pts, p) {
        return dice.len();
    }
    let mut most = 0;
    for (i, _, next) in singles(pts, p, dice) {
        most = most.max(1 + best(&next, p, &without(dice, i)));
        if most == dice.len() {
            break;
        }
    }
    most
}

/// A turn being made.
struct Turn {
    pts: Pts,
    /// Dice not used.
    left: Vec<u8>,
    /// Steps that may come next.
    next: Vec<Step>,
    /// Nothing more can be done: it can be sent.
    done: bool,
}

/// Checks `steps` for `roll`, one by one, against all the rules.
fn turn(start: &Pts, p: usize, roll: [u8; 2], steps: &[Step]) -> Option<Turn> {
    let dice: Vec<u8> = if roll[0] == roll[1] { vec![roll[0]; 4] } else { roll.to_vec() };
    let usable = best(start, p, &dice);
    let (mut pts, mut left, mut used) = (*start, dice, 0);
    loop {
        let mut next: Vec<(usize, Step, Pts)> = Vec::new();
        if used < usable && !won(&pts, p) {
            next = singles(&pts, p, &left).filter(|(i, _, n)| used + 1 + best(n, p, &without(&left, *i)) == usable).collect();
            // Only one of the two dice can be used: it must be the larger.
            if usable == 1 && roll[0] != roll[1] {
                let larger = roll[0].max(roll[1]);
                if next.iter().any(|(_, s, _)| s.1 == larger) {
                    next.retain(|(_, s, _)| s.1 == larger);
                }
            }
        }
        if used == steps.len() {
            let done = next.is_empty();
            return Some(Turn { pts, left, next: next.into_iter().map(|(_, s, _)| s).collect(), done });
        }
        let (i, _, n) = next.into_iter().find(|(_, s, _)| *s == steps[used])?;
        pts = n;
        left.remove(i);
        used += 1;
    }
}

/// The dice of turn number `n` (0 = the first), from the roller's value and the
/// other player's.
fn dice(id: u32, n: u16, roller: &fair::Link, other: &fair::Link) -> [u8; 2] {
    let mut s = fair::Stream::new(&[b"backgammon", &id.to_le_bytes(), &n.to_le_bytes(), roller, other]);
    loop {
        let d = [s.below(6) as u8 + 1, s.below(6) as u8 + 1];
        if n > 0 || d[0] != d[1] {
            return d;
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Last {
    by: u8,
    dice: [u8; 2],
    steps: Vec<Step>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Backgammon {
    me: u8,
    /// Our secret. Never sent.
    seed: Option<[u8; 32]>,
    /// The number of the last chain value we have sent.
    sent: u16,
    /// The latest value of the other side.
    theirs: fair::Link,
    pts: Pts,
    accepted: bool,
    to_move: u8,
    /// Turns made.
    turns: u16,
    /// Our dice, when it is our turn. The other side's are not known here.
    roll: Option<[u8; 2]>,
    last: Option<Last>,
}

impl Default for Backgammon {
    fn default() -> Self {
        // The challenged player acts first, by accepting.
        Backgammon { me: 1, seed: None, sent: 0, theirs: [0; fair::LINK], pts: [start(), start()], accepted: false, to_move: 1, turns: 0, roll: None, last: None }
    }
}

fn seed(rng: &mut dyn FnMut(&mut [u8])) -> [u8; 32] {
    let mut s = [0; 32];
    rng(&mut s);
    s
}

fn link_of(v: &[u8]) -> Result<fair::Link, &'static str> {
    v.try_into().map_err(|_| "Not a valid move")
}

/// The text form of the steps: `24.6,13.5`; `pass` or nothing for none.
fn parse(choice: &str) -> Result<Vec<Step>, &'static str> {
    if choice == "pass" || choice.is_empty() {
        return Ok(Vec::new());
    }
    choice
        .split(',')
        .map(|s| {
            let (from, die) = s.split_once('.')?;
            Some((from.parse().ok()?, die.parse().ok()?))
        })
        .collect::<Option<Vec<Step>>>()
        .filter(|v| v.len() <= 4)
        .ok_or("That move is not allowed")
}

impl Backgammon {
    fn winner(&self) -> Option<u8> {
        (0..2).find(|p| won(&self.pts, *p as usize))
    }

    /// Value `n` of our chain.
    fn value(&self, n: u16) -> Result<fair::Link, &'static str> {
        self.seed.and_then(|s| fair::link(&s, n)).ok_or("The game is too long")
    }

    /// It has become our turn: our dice.
    fn roll_ours(&mut self, id: u32) {
        self.roll = match (self.winner(), self.value(self.sent + 1)) {
            (None, Ok(v)) => Some(dice(id, self.turns, &v, &self.theirs)),
            _ => None,
        };
    }

    fn finish(&mut self, player: u8, roll: [u8; 2], steps: &[Step]) -> Result<(), &'static str> {
        let t = turn(&self.pts, player as usize, roll, steps).filter(|t| t.done).ok_or("That move is not allowed")?;
        self.pts = t.pts;
        self.last = Some(Last { by: player, dice: roll, steps: steps.to_vec() });
        self.turns += 1;
        self.to_move = 1 - player;
        Ok(())
    }

    fn picture(&self, me: u8, pts: &Pts) -> Value {
        let (mine, theirs) = (&pts[me as usize], &pts[1 - me as usize]);
        // Points 1-24 from our side: ours positive, theirs negative.
        let points: Vec<i32> = (1..BAR).map(|i| mine[i as usize] as i32 - theirs[(BAR - i) as usize] as i32).collect();
        let gammon = self.winner().is_some_and(|w| pts[1 - w as usize][OFF as usize] == 0);
        // The last turn, as seen on our board.
        let last = self.last.as_ref().map(|l| {
            let flip = |p: u8| if l.by == me || p == OFF || p == BAR { p } else { BAR - p };
            let moved: Vec<[u8; 2]> = l.steps.iter().map(|&(from, die)| [flip(from), flip(target(from, die))]).collect();
            json!({ "mine": l.by == me, "dice": l.dice, "moved": moved })
        });
        json!({
            "points": points,
            "bar": [mine[BAR as usize], theirs[BAR as usize]],
            "off": [mine[OFF as usize], theirs[OFF as usize]],
            "accept": !self.accepted && me == 1,
            "dice": null,
            "left": [],
            "steps": [],
            "done": false,
            "last": last,
            "gammon": gammon,
        })
    }

    /// The board with some of our steps made, and what may come next.
    fn shown(&self, me: u8, steps: &[Step]) -> Option<Value> {
        let Some(roll) = self.roll.filter(|_| self.accepted && self.to_move == me && self.winner().is_none()) else {
            return steps.is_empty().then(|| self.picture(me, &self.pts));
        };
        let t = turn(&self.pts, me as usize, roll, steps)?;
        let mut v = self.picture(me, &t.pts);
        v["dice"] = json!(roll);
        v["left"] = json!(t.left);
        v["steps"] = json!(t.next.iter().map(|&(from, die)| [from, die, target(from, die)]).collect::<Vec<_>>());
        v["done"] = t.done.into();
        Some(v)
    }
}

impl Rules for Backgammon {
    fn open(&mut self, _ctx: Ctx, _choice: &str, rng: &mut dyn FnMut(&mut [u8])) -> Result<Vec<u8>, &'static str> {
        self.me = 0;
        self.seed = Some(seed(rng));
        Ok(self.value(0)?.to_vec())
    }

    fn opened(&mut self, _ctx: Ctx, payload: &[u8]) -> Result<(), &'static str> {
        self.me = 1;
        self.theirs = payload.try_into().map_err(|_| "Not a valid challenge")?;
        Ok(())
    }

    fn turn(&self) -> Option<u8> {
        self.winner().is_none().then_some(self.to_move)
    }

    fn outcome(&self) -> Option<Option<u8>> {
        self.winner().map(Some)
    }

    /// `choice`: `accept`, `pass` or the steps (`24.6,13.5`).
    fn compose(&mut self, _ctx: Ctx, me: u8, choice: &str, rng: &mut dyn FnMut(&mut [u8])) -> Result<Vec<u8>, &'static str> {
        if self.winner().is_some() || self.to_move != me {
            return Err("It is not your turn");
        }
        if !self.accepted {
            if choice != "accept" {
                return Err("Accept the game first");
            }
            self.seed = Some(seed(rng));
            let payload = [self.value(0)?, self.value(1)?].concat();
            (self.sent, self.accepted, self.to_move) = (1, true, 0);
            return Ok(payload);
        }
        let steps = parse(choice)?;
        let roll = self.roll.ok_or("It is not your turn")?;
        let value = self.value(self.sent + 1)?;
        self.finish(me, roll, &steps)?;
        self.sent += 1;
        self.roll = None;
        let mut payload = value.to_vec();
        payload.extend(steps.iter().map(|(from, die)| from << 3 | die));
        Ok(payload)
    }

    fn apply(&mut self, ctx: Ctx, player: u8, payload: &[u8]) -> Result<(), &'static str> {
        if self.winner().is_some() || self.to_move != player || player == self.me {
            return Err("It is not your turn");
        }
        if !self.accepted {
            if payload.len() != 2 * fair::LINK {
                return Err("Not a valid move");
            }
            let (anchor, first) = (link_of(&payload[..fair::LINK])?, link_of(&payload[fair::LINK..])?);
            if !fair::follows(&anchor, &first) {
                return Err("Not a valid move");
            }
            (self.theirs, self.accepted, self.to_move) = (first, true, 0);
            self.roll_ours(ctx.id);
            return Ok(());
        }
        let (value, steps) = payload.split_at_checked(fair::LINK).ok_or("Not a valid move")?;
        let value = link_of(value)?;
        // The only value they can send is the next one of their chain.
        if !fair::follows(&self.theirs, &value) || steps.len() > 4 {
            return Err("Not a valid move");
        }
        let steps: Vec<Step> = steps.iter().map(|b| (b >> 3, b & 7)).collect();
        // Their dice: their value and the last one we sent.
        let roll = dice(ctx.id, self.turns, &value, &self.value(self.sent)?);
        self.finish(player, roll, &steps)?;
        self.theirs = value;
        self.roll_ours(ctx.id);
        Ok(())
    }

    /// No checker can move: the turn is passed at once.
    fn forced(&self, me: u8) -> Option<&'static str> {
        let roll = self.roll.filter(|_| self.to_move == me)?;
        turn(&self.pts, me as usize, roll, &[])?.done.then_some("pass")
    }

    fn view(&self, me: u8) -> Value {
        self.shown(me, &[]).unwrap_or(Value::Null)
    }

    fn preview(&self, me: u8, choice: &str) -> Option<Value> {
        self.shown(me, &parse(choice).ok()?)
    }
}

#[cfg(test)]
mod tests;
