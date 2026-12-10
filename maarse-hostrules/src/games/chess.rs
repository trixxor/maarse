//! Chess with all the rules. The challenged player has white and moves first.
//!
//! Only the moves are kept; the position, the repetitions and the 50-move
//! count are replayed from them. Threefold repetition, 50 moves without a
//! capture or pawn move and too little material to mate end the game as a draw
//! at once (no claim is needed). A draw is offered together with a move and
//! accepted instead of moving; moving declines it.
//!
//! A move is two bytes: from (6 bits), to (6 bits), promotion piece (3 bits)
//! and "I offer a draw" (1 bit). Accepting a draw is the single byte `D`.
//! Squares are 0 = a1 to 63 = h8.

use super::{Ctx, Rules};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const PAWN: i8 = 1;
const KNIGHT: i8 = 2;
const BISHOP: i8 = 3;
const ROOK: i8 = 4;
const QUEEN: i8 = 5;
const KING: i8 = 6;

/// Castling rights: white short and long, black short and long.
const WK: u8 = 1;
const WQ: u8 = 2;
const BK: u8 = 4;
const BQ: u8 = 8;

const ACCEPT_DRAW: u8 = b'D';
const OFFER: u16 = 0x8000;

const KNIGHT_STEPS: [(i8, i8); 8] = [(1, 2), (2, 1), (2, -1), (1, -2), (-1, -2), (-2, -1), (-2, 1), (-1, 2)];
const KING_STEPS: [(i8, i8); 8] = [(1, 1), (1, -1), (-1, -1), (-1, 1), (0, 1), (1, 0), (0, -1), (-1, 0)];
const DIAGONAL: [(i8, i8); 4] = [(1, 1), (1, -1), (-1, -1), (-1, 1)];
const STRAIGHT: [(i8, i8); 4] = [(0, 1), (1, 0), (0, -1), (-1, 0)];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Move {
    from: u8,
    to: u8,
    /// The piece a pawn becomes (0 for any other move).
    promo: i8,
}

impl Move {
    fn pack(self) -> u16 {
        self.from as u16 | (self.to as u16) << 6 | (self.promo as u16) << 12
    }

    fn unpack(v: u16) -> Move {
        Move { from: (v & 63) as u8, to: (v >> 6 & 63) as u8, promo: (v >> 12 & 7) as i8 }
    }

    fn text(self) -> String {
        let sq = |s: u8| format!("{}{}", (b'a' + s % 8) as char, s / 8 + 1);
        let promo = match self.promo {
            KNIGHT => "n",
            BISHOP => "b",
            ROOK => "r",
            QUEEN => "q",
            _ => "",
        };
        format!("{}{}{promo}", sq(self.from), sq(self.to))
    }
}

/// White pieces are positive, black negative.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pos {
    board: [i8; 64],
    white: bool,
    castle: u8,
    /// The square behind a pawn that has just moved two.
    ep: Option<u8>,
    /// Half moves since the last capture or pawn move.
    quiet: u16,
}

fn step(sq: u8, df: i8, dr: i8) -> Option<u8> {
    let (f, r) = ((sq % 8) as i8 + df, (sq / 8) as i8 + dr);
    ((0..8).contains(&f) && (0..8).contains(&r)).then(|| (r * 8 + f) as u8)
}

impl Pos {
    fn start() -> Pos {
        let mut board = [0i8; 64];
        for (f, p) in [ROOK, KNIGHT, BISHOP, QUEEN, KING, BISHOP, KNIGHT, ROOK].iter().enumerate() {
            board[f] = *p;
            board[8 + f] = PAWN;
            board[48 + f] = -PAWN;
            board[56 + f] = -p;
        }
        Pos { board, white: true, castle: WK | WQ | BK | BQ, ep: None, quiet: 0 }
    }

    fn at(&self, s: u8) -> i8 {
        self.board[s as usize]
    }

    /// Is `sq` attacked by white (`by_white`) or black?
    fn attacked(&self, sq: u8, by_white: bool) -> bool {
        let sign = if by_white { 1 } else { -1 };
        let pawn_rank = if by_white { -1 } else { 1 };
        if [-1, 1].iter().any(|df| step(sq, *df, pawn_rank).is_some_and(|s| self.at(s) == sign * PAWN)) {
            return true;
        }
        if KNIGHT_STEPS.iter().any(|(f, r)| step(sq, *f, *r).is_some_and(|s| self.at(s) == sign * KNIGHT)) {
            return true;
        }
        if KING_STEPS.iter().any(|(f, r)| step(sq, *f, *r).is_some_and(|s| self.at(s) == sign * KING)) {
            return true;
        }
        for (dirs, slider) in [(DIAGONAL, BISHOP), (STRAIGHT, ROOK)] {
            for (df, dr) in dirs {
                let mut s = sq;
                while let Some(n) = step(s, df, dr) {
                    s = n;
                    if self.at(s) == 0 {
                        continue;
                    }
                    let p = self.at(s) * sign;
                    if p == slider || p == QUEEN {
                        return true;
                    }
                    break;
                }
            }
        }
        false
    }

    fn king(&self, white: bool) -> Option<u8> {
        let k = if white { KING } else { -KING };
        (0..64u8).find(|s| self.at(*s) == k)
    }

    fn in_check(&self, white: bool) -> bool {
        self.king(white).is_some_and(|k| self.attacked(k, !white))
    }

    /// Moves that follow how the pieces move, also ones leaving the king in
    /// check.
    fn pseudo(&self, out: &mut Vec<Move>) {
        let sign: i8 = if self.white { 1 } else { -1 };
        for from in 0..64u8 {
            let p = self.at(from) * sign;
            if p <= 0 {
                continue;
            }
            match p {
                PAWN => self.pawn(from, sign, out),
                KNIGHT | KING => {
                    for (df, dr) in if p == KNIGHT { KNIGHT_STEPS } else { KING_STEPS } {
                        if let Some(to) = step(from, df, dr)
                            && self.at(to) * sign <= 0
                        {
                            out.push(Move { from, to, promo: 0 });
                        }
                    }
                    if p == KING {
                        self.castling(from, out);
                    }
                }
                _ => {
                    for (dirs, slider) in [(DIAGONAL, BISHOP), (STRAIGHT, ROOK)] {
                        if p != slider && p != QUEEN {
                            continue;
                        }
                        for (df, dr) in dirs {
                            let mut s = from;
                            while let Some(to) = step(s, df, dr) {
                                if self.at(to) * sign > 0 {
                                    break;
                                }
                                out.push(Move { from, to, promo: 0 });
                                if self.at(to) != 0 {
                                    break;
                                }
                                s = to;
                            }
                        }
                    }
                }
            }
        }
    }

    fn pawn(&self, from: u8, sign: i8, out: &mut Vec<Move>) {
        let mut push = |to: u8| {
            if to / 8 == 0 || to / 8 == 7 {
                out.extend([QUEEN, ROOK, BISHOP, KNIGHT].map(|promo| Move { from, to, promo }));
            } else {
                out.push(Move { from, to, promo: 0 });
            }
        };
        if let Some(one) = step(from, 0, sign)
            && self.at(one) == 0
        {
            push(one);
            if from / 8 == (if sign > 0 { 1 } else { 6 })
                && let Some(two) = step(one, 0, sign)
                && self.at(two) == 0
            {
                push(two);
            }
        }
        for df in [-1, 1] {
            if let Some(to) = step(from, df, sign)
                && (self.at(to) * sign < 0 || self.ep == Some(to))
            {
                push(to);
            }
        }
    }

    /// The king may not be in check, pass an attacked square or land on one
    /// (the last is checked like any move); the squares between must be empty.
    fn castling(&self, from: u8, out: &mut Vec<Move>) {
        let (home, short, long) = if self.white { (4, WK, WQ) } else { (60, BK, BQ) };
        if from != home || self.castle & (short | long) == 0 || self.attacked(home, !self.white) {
            return;
        }
        let rook = if self.white { ROOK } else { -ROOK };
        let free = |s: u8| self.at(s) == 0;
        if self.castle & short != 0 && self.at(home + 3) == rook && free(home + 1) && free(home + 2) && !self.attacked(home + 1, !self.white) {
            out.push(Move { from, to: home + 2, promo: 0 });
        }
        if self.castle & long != 0 && self.at(home - 4) == rook && free(home - 1) && free(home - 2) && free(home - 3) && !self.attacked(home - 1, !self.white) {
            out.push(Move { from, to: home - 2, promo: 0 });
        }
    }

    /// The position after a move from [`Pos::pseudo`].
    fn after(&self, m: Move) -> Pos {
        let mut n = *self;
        let piece = self.at(m.from);
        let kind = piece.abs();
        let capture = self.at(m.to) != 0;
        n.board[m.from as usize] = 0;
        n.board[m.to as usize] = if m.promo != 0 { m.promo * piece.signum() } else { piece };
        n.ep = None;
        if kind == PAWN {
            if self.ep == Some(m.to) {
                // The captured pawn stands beside the one that moved.
                n.board[(m.from / 8 * 8 + m.to % 8) as usize] = 0;
            }
            if m.from.abs_diff(m.to) == 16 {
                n.ep = Some((m.from + m.to) / 2);
            }
        }
        if kind == KING && m.from.abs_diff(m.to) == 2 {
            let (rook_from, rook_to) = if m.to > m.from { (m.from + 3, m.from + 1) } else { (m.from - 4, m.from - 1) };
            n.board[rook_to as usize] = n.board[rook_from as usize];
            n.board[rook_from as usize] = 0;
        }
        // A king or rook that moves, or a rook that is taken, ends that right.
        for s in [m.from, m.to] {
            n.castle &= !match s {
                4 => WK | WQ,
                7 => WK,
                0 => WQ,
                60 => BK | BQ,
                63 => BK,
                56 => BQ,
                _ => 0,
            };
        }
        n.quiet = if kind == PAWN || capture { 0 } else { self.quiet.saturating_add(1) };
        n.white = !self.white;
        n
    }

    fn legal(&self) -> Vec<Move> {
        let mut all = Vec::with_capacity(48);
        self.pseudo(&mut all);
        all.retain(|m| !self.after(*m).in_check(self.white));
        all
    }

    /// What makes two positions the same for the repetition rule: an en
    /// passant square counts only when the capture can really be made.
    fn key(&self) -> ([i8; 64], bool, u8, Option<u8>) {
        let ep = self.ep.filter(|e| self.legal().iter().any(|m| m.to == *e && self.at(m.from).abs() == PAWN));
        (self.board, self.white, self.castle, ep)
    }

    /// Neither side can ever mate: bare kings, one knight or bishop, or only
    /// bishops on squares of one colour.
    fn dead(&self) -> bool {
        let others: Vec<(u8, i8)> = (0..64u8).filter(|s| self.at(*s) != 0 && self.at(*s).abs() != KING).map(|s| (s, self.at(s).abs())).collect();
        let colour = |s: u8| (s / 8 + s % 8) % 2;
        match others.as_slice() {
            [] => true,
            [(_, p)] if *p == KNIGHT || *p == BISHOP => true,
            all => all.iter().all(|(s, p)| *p == BISHOP && colour(*s) == colour(all[0].0)),
        }
    }
}

/// How a game on the board ended: the winner (`None` a draw) and why.
type End = (Option<u8>, &'static str);

/// White is the challenged player (1).
fn player(white: bool) -> u8 {
    u8::from(white)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Chess {
    moves: Vec<u16>,
    /// Who offered a draw with the last move.
    offer: Option<u8>,
    agreed: bool,
}

impl Chess {
    /// The position now and how often it has been there.
    fn replay(&self) -> (Pos, usize) {
        let mut p = Pos::start();
        // Only positions since the last capture or pawn move can come again.
        let mut since = vec![p];
        for m in &self.moves {
            p = p.after(Move::unpack(*m));
            if p.quiet == 0 {
                since.clear();
            }
            since.push(p);
        }
        let key = p.key();
        let seen = since.iter().filter(|q| q.board == p.board && q.white == p.white && q.key() == key).count();
        (p, seen)
    }

    fn end(&self) -> Option<End> {
        if self.agreed {
            return Some((None, "agreed"));
        }
        let (p, seen) = self.replay();
        if p.legal().is_empty() {
            return Some(if p.in_check(p.white) { (Some(player(!p.white)), "mate") } else { (None, "stalemate") });
        }
        let why = if p.dead() {
            "material"
        } else if p.quiet >= 100 {
            "fifty"
        } else if seen >= 3 {
            "repetition"
        } else {
            return None;
        };
        Some((None, why))
    }

    fn to_move(&self) -> u8 {
        player(self.moves.len().is_multiple_of(2))
    }

    fn make(&mut self, who: u8, m: Move, offer: bool) -> Result<(), &'static str> {
        if self.end().is_some() || self.to_move() != who {
            return Err("It is not your turn");
        }
        if !self.replay().0.legal().contains(&m) {
            return Err("That move is not allowed");
        }
        self.moves.push(m.pack());
        self.offer = offer.then_some(who);
        Ok(())
    }

    fn accept(&mut self, who: u8) -> Result<(), &'static str> {
        if self.end().is_some() || self.to_move() != who || self.offer != Some(1 - who) {
            return Err("No draw has been offered");
        }
        self.agreed = true;
        Ok(())
    }
}

impl Rules for Chess {
    fn open(&mut self, _ctx: Ctx, _choice: &str, _rng: &mut dyn FnMut(&mut [u8])) -> Result<Vec<u8>, &'static str> {
        Ok(Vec::new())
    }

    fn opened(&mut self, _ctx: Ctx, payload: &[u8]) -> Result<(), &'static str> {
        if payload.is_empty() { Ok(()) } else { Err("Not a valid challenge") }
    }

    fn turn(&self) -> Option<u8> {
        self.end().is_none().then(|| self.to_move())
    }

    fn outcome(&self) -> Option<Option<u8>> {
        self.end().map(|e| e.0)
    }

    /// `choice`: `e2e4`, `e7e8q`, the same with `=` to offer a draw, or `draw`.
    fn compose(&mut self, _ctx: Ctx, me: u8, choice: &str, _rng: &mut dyn FnMut(&mut [u8])) -> Result<Vec<u8>, &'static str> {
        if choice == "draw" {
            self.accept(me)?;
            return Ok(vec![ACCEPT_DRAW]);
        }
        let (text, offer) = match choice.strip_suffix('=') {
            Some(t) => (t, true),
            None => (choice, false),
        };
        let m = self.replay().0.legal().into_iter().find(|m| m.text() == text).ok_or("That move is not allowed")?;
        self.make(me, m, offer)?;
        Ok((m.pack() | if offer { OFFER } else { 0 }).to_le_bytes().to_vec())
    }

    fn apply(&mut self, _ctx: Ctx, who: u8, payload: &[u8]) -> Result<(), &'static str> {
        match *payload {
            [ACCEPT_DRAW] => self.accept(who),
            [a, b] => {
                let v = u16::from_le_bytes([a, b]);
                self.make(who, Move::unpack(v), v & OFFER != 0)
            }
            _ => Err("Not a valid move"),
        }
    }

    /// Squares are given as they are shown: 0 is top left, our own side at the
    /// bottom.
    fn view(&self, me: u8) -> Value {
        let (p, _) = self.replay();
        let white = me == 1;
        // Turning the board is its own inverse.
        let shown = |s: u8| if white { (7 - s / 8) * 8 + s % 8 } else { s / 8 * 8 + (7 - s % 8) };
        let cells: String = (0..64u8)
            .map(|i| {
                let piece = p.at(shown(i));
                let c = b".PNBRQK"[piece.unsigned_abs() as usize] as char;
                if piece < 0 { c.to_ascii_lowercase() } else { c }
            })
            .collect();
        let end = self.end();
        let mine = end.is_none() && self.to_move() == me;
        let moves: Vec<Value> = if mine { p.legal().into_iter().map(|m| json!([shown(m.from), shown(m.to), m.text()])).collect() } else { Vec::new() };
        let last = self.moves.last().map(|m| Move::unpack(*m)).map(|m| [shown(m.from), shown(m.to)]);
        let check = if p.in_check(p.white) { p.king(p.white).map(shown) } else { None };
        json!({
            "cells": cells,
            "white": white,
            "moves": moves,
            "last": last,
            "check": check,
            "offer": mine && self.offer == Some(1 - me),
            "offered": end.is_none() && self.offer == Some(me),
            "end": end.map(|e| e.1),
        })
    }

    /// The board with the move not yet sent.
    fn preview(&self, me: u8, choice: &str) -> Option<Value> {
        if choice.is_empty() {
            return Some(self.view(me));
        }
        let mut next = self.clone();
        next.compose(Ctx { id: 0, seq: 0 }, me, choice, &mut |_| {}).ok()?;
        Some(next.view(me))
    }
}

#[cfg(test)]
mod tests;
