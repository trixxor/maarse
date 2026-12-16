//! Four in a row: 7 columns, 6 rows. The challenged player starts.

use super::{Ctx, Rules};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const COLS: usize = 7;
const ROWS: usize = 6;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Four {
    /// Row by row from the top: 0 empty, 1 the challenger, 2 the challenged.
    cells: Vec<u8>,
    turn: u8,
    last: Option<usize>,
}

impl Default for Four {
    fn default() -> Self {
        Four { cells: vec![0; COLS * ROWS], turn: 1, last: None }
    }
}

impl Four {
    fn drop_disc(&mut self, player: u8, col: usize) -> Result<(), &'static str> {
        if col >= COLS {
            return Err("There is no such column");
        }
        if self.turn != player || self.line().is_some() {
            return Err("It is not your turn");
        }
        let row = (0..ROWS).rev().find(|r| self.cells[r * COLS + col] == 0).ok_or("That column is full")?;
        self.cells[row * COLS + col] = player + 1;
        self.last = Some(row * COLS + col);
        self.turn = 1 - player;
        Ok(())
    }

    /// The four cells that won, if any.
    fn line(&self) -> Option<[usize; 4]> {
        let inside = |r: isize, c: isize| r >= 0 && r < ROWS as isize && c >= 0 && c < COLS as isize;
        for r in 0..ROWS as isize {
            for c in 0..COLS as isize {
                for (dr, dc) in [(0, 1), (1, 0), (1, 1), (1, -1)] {
                    if !inside(r + 3 * dr, c + 3 * dc) {
                        continue;
                    }
                    let cells: [usize; 4] = core::array::from_fn(|i| ((r + dr * i as isize) * COLS as isize + c + dc * i as isize) as usize);
                    let first = self.cells[cells[0]];
                    if first != 0 && cells.iter().all(|i| self.cells[*i] == first) {
                        return Some(cells);
                    }
                }
            }
        }
        None
    }
}

impl Rules for Four {
    fn open(&mut self, _ctx: Ctx, _choice: &str, _rng: &mut dyn FnMut(&mut [u8])) -> Result<Vec<u8>, &'static str> {
        Ok(Vec::new())
    }

    fn opened(&mut self, _ctx: Ctx, payload: &[u8]) -> Result<(), &'static str> {
        if payload.is_empty() { Ok(()) } else { Err("Not a valid challenge") }
    }

    fn turn(&self) -> Option<u8> {
        self.outcome().is_none().then_some(self.turn)
    }

    fn outcome(&self) -> Option<Option<u8>> {
        if let Some(l) = self.line() {
            return Some(Some(self.cells[l[0]] - 1));
        }
        self.cells.iter().all(|c| *c != 0).then_some(None)
    }

    fn compose(&mut self, _ctx: Ctx, me: u8, choice: &str, _rng: &mut dyn FnMut(&mut [u8])) -> Result<Vec<u8>, &'static str> {
        let col: u8 = choice.parse().map_err(|_| "There is no such column")?;
        self.drop_disc(me, col as usize)?;
        Ok(vec![col])
    }

    fn apply(&mut self, _ctx: Ctx, player: u8, payload: &[u8]) -> Result<(), &'static str> {
        let &[col] = payload else { return Err("Not a valid move") };
        self.drop_disc(player, col as usize)
    }

    fn view(&self, me: u8) -> Value {
        // 'm' mine, 't' theirs, '.' empty.
        let cells: String = self.cells.iter().map(|c| if *c == 0 { '.' } else if *c == me + 1 { 'm' } else { 't' }).collect();
        let open: Vec<usize> = (0..COLS).filter(|c| self.cells[*c] == 0).collect();
        json!({ "cells": cells, "last": self.last, "line": self.line(), "open": open })
    }
}
