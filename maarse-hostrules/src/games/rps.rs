//! Rock, paper, scissors, first to three rounds.
//!
//! The challenger's choice is hidden with commit-reveal; the other player
//! answers in the open (the challenger cannot change its choice any more).
//!
//! ```text
//! challenge          commit(round 1)
//! challenged player  choice
//! challenger         choice | salt | commit(next round)     (no commit when the match is over)
//! ```

use super::{Ctx, Rules};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const WINS: u8 = 3;
const SALT: usize = 8;
const COMMIT: usize = 16;
const NAMES: [&str; 3] = ["r", "p", "s"];

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Rps {
    /// Finished and revealed rounds: (challenger's choice, other choice).
    rounds: Vec<(u8, u8)>,
    /// The challenger's commitment for the round being played.
    commit: [u8; COMMIT],
    /// The challenged player's answer to it.
    answer: Option<u8>,
    /// Only on the challenger's side, never sent before the reveal.
    secret: Option<(u8, [u8; SALT])>,
}

fn commitment(ctx: Ctx, round: usize, choice: u8, salt: &[u8]) -> [u8; COMMIT] {
    let mut h = Sha256::new();
    h.update(b"maarse-games rps");
    h.update(ctx.id.to_le_bytes());
    h.update((round as u16).to_le_bytes());
    h.update([choice]);
    h.update(salt);
    h.finalize()[..COMMIT].try_into().unwrap()
}

/// 1 the first wins, -1 the second, 0 a draw.
fn beats(a: u8, b: u8) -> i8 {
    match (3 + a - b) % 3 {
        1 => 1,
        2 => -1,
        _ => 0,
    }
}

fn parse(choice: &str) -> Result<u8, &'static str> {
    NAMES.iter().position(|n| *n == choice).map(|i| i as u8).ok_or("Choose rock, paper or scissors")
}

fn score(rounds: &[(u8, u8)]) -> [u8; 2] {
    let mut s = [0u8; 2];
    for &(a, b) in rounds {
        match beats(a, b) {
            1 => s[0] += 1,
            -1 => s[1] += 1,
            _ => {}
        }
    }
    s
}

fn winner(rounds: &[(u8, u8)]) -> Option<u8> {
    score(rounds).iter().position(|s| *s >= WINS).map(|i| i as u8)
}

impl Rps {
    /// A new hidden choice for the round after the finished ones.
    fn hide(&mut self, ctx: Ctx, choice: u8, rng: &mut dyn FnMut(&mut [u8])) {
        let mut salt = [0u8; SALT];
        rng(&mut salt);
        self.commit = commitment(ctx, self.rounds.len(), choice, &salt);
        self.secret = Some((choice, salt));
    }

    /// The round the challenger knows but has not revealed.
    fn unrevealed(&self) -> Option<(u8, u8)> {
        Some((self.secret?.0, self.answer?))
    }

    /// Would the unrevealed round end the match?
    fn last_round(&self) -> bool {
        let Some(round) = self.unrevealed() else { return false };
        let mut r = self.rounds.clone();
        r.push(round);
        winner(&r).is_some()
    }
}

impl Rules for Rps {
    fn open(&mut self, ctx: Ctx, choice: &str, rng: &mut dyn FnMut(&mut [u8])) -> Result<Vec<u8>, &'static str> {
        let c = parse(choice)?;
        self.hide(ctx, c, rng);
        Ok(self.commit.to_vec())
    }

    fn opened(&mut self, _ctx: Ctx, payload: &[u8]) -> Result<(), &'static str> {
        self.commit = payload.try_into().map_err(|_| "Not a valid challenge")?;
        Ok(())
    }

    fn turn(&self) -> Option<u8> {
        if winner(&self.rounds).is_some() {
            None
        } else {
            Some(if self.answer.is_none() { 1 } else { 0 })
        }
    }

    fn outcome(&self) -> Option<Option<u8>> {
        winner(&self.rounds).map(Some)
    }

    fn compose(&mut self, ctx: Ctx, me: u8, choice: &str, rng: &mut dyn FnMut(&mut [u8])) -> Result<Vec<u8>, &'static str> {
        if self.turn() != Some(me) {
            return Err("It is not your turn");
        }
        if me == 1 {
            let c = parse(choice)?;
            self.answer = Some(c);
            return Ok(vec![c]);
        }
        let next = if self.last_round() { None } else { Some(parse(choice)?) };
        let (Some((mine, salt)), Some(theirs)) = (self.secret, self.answer) else {
            return Err("The hidden choice is missing");
        };
        (self.secret, self.answer) = (None, None);
        self.rounds.push((mine, theirs));
        let mut out = vec![mine];
        out.extend_from_slice(&salt);
        if let Some(c) = next {
            self.hide(ctx, c, rng);
            out.extend_from_slice(&self.commit);
        }
        Ok(out)
    }

    fn apply(&mut self, ctx: Ctx, player: u8, payload: &[u8]) -> Result<(), &'static str> {
        if self.turn() != Some(player) {
            return Err("It is not their turn");
        }
        if player == 1 {
            let &[c] = payload else { return Err("Not a valid choice") };
            if c > 2 {
                return Err("Not a valid choice");
            }
            self.answer = Some(c);
            return Ok(());
        }
        let theirs = self.answer.ok_or("Nothing to reveal")?;
        if payload.len() != 1 + SALT && payload.len() != 1 + SALT + COMMIT {
            return Err("Not a valid reveal");
        }
        let (c, salt) = (payload[0], &payload[1..1 + SALT]);
        if c > 2 || commitment(ctx, self.rounds.len(), c, salt) != self.commit {
            return Err("The reveal does not match the hidden choice");
        }
        let mut rounds = self.rounds.clone();
        rounds.push((c, theirs));
        let next = &payload[1 + SALT..];
        // A commitment for another round exactly when the match goes on.
        if next.is_empty() != winner(&rounds).is_some() {
            return Err("Not a valid reveal");
        }
        if !next.is_empty() {
            self.commit = next.try_into().map_err(|_| "Not a valid reveal")?;
        }
        self.rounds = rounds;
        self.answer = None;
        Ok(())
    }

    fn forced(&self, me: u8) -> Option<&'static str> {
        // The last round needs no further choice: reveal at once.
        (me == 0 && self.last_round()).then_some("reveal")
    }

    fn view(&self, me: u8) -> Value {
        let mut rounds = self.rounds.clone();
        // The challenger already knows the round it has not revealed yet.
        if me == 0 {
            rounds.extend(self.unrevealed());
        }
        let s = score(&rounds);
        let list: Vec<Value> = rounds
            .iter()
            .map(|&(a, b)| {
                let (mine, theirs) = if me == 0 { (a, b) } else { (b, a) };
                json!({ "mine": NAMES[mine as usize], "theirs": NAMES[theirs as usize], "won": beats(mine, theirs) })
            })
            .collect();
        // My choice for the round that is not decided yet.
        let chosen = match me {
            0 if self.answer.is_none() => self.secret.map(|s| NAMES[s.0 as usize]),
            1 => self.answer.map(|c| NAMES[c as usize]),
            _ => None,
        };
        json!({ "mine": s[me as usize], "theirs": s[1 - me as usize], "rounds": list, "chosen": chosen })
    }
}
