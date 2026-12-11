use super::*;

const CTX: Ctx = Ctx { id: 7, seq: 0 };

fn rng(mut seed: u8) -> impl FnMut(&mut [u8]) {
    move |b: &mut [u8]| {
        for x in b {
            seed = seed.wrapping_mul(33).wrapping_add(17);
            *x = seed;
        }
    }
}

fn start(lang: &str) -> [Words; 2] {
    let (mut a, mut b) = (Words::default(), Words::default());
    let c = a.open(CTX, lang, &mut rng(1)).unwrap();
    b.opened(CTX, &c).unwrap();
    let acc = b.compose(CTX, 1, "accept", &mut rng(9)).unwrap();
    a.apply(CTX, 1, &acc).unwrap();
    [a, b]
}

/// `from` makes a move and `to` applies it; a forced reveal is answered at once.
fn send(g: &mut [Words; 2], from: usize, choice: &str) -> Result<(), &'static str> {
    let m = g[from].compose(CTX, from as u8, choice, &mut |_| {})?;
    g[1 - from].apply(CTX, from as u8, &m)?;
    let to = 1 - from;
    if let Some(c) = g[to].forced(to as u8) {
        return send(g, to, c);
    }
    Ok(())
}

/// The best play our rack allows: (points, choice).
fn best(w: &Words) -> Option<(i32, String)> {
    let lang = w.lang().unwrap();
    let list = list_for(lang).unwrap();
    let mut best: Option<(i32, String)> = None;
    let mut sorted: Vec<&String> = list.words.iter().collect();
    sorted.sort();
    for word in sorted {
        let idx: Vec<u8> = word.chars().map(|c| lang.index(c).unwrap()).collect();
        for vertical in [false, true] {
            for start in 0..CELLS {
                let (r, c) = (start / SIZE, start % SIZE);
                if (vertical && r + idx.len() > SIZE) || (!vertical && c + idx.len() > SIZE) {
                    continue;
                }
                let mut rack = w.rack.clone();
                let mut put: Vec<Put> = Vec::new();
                let mut ok = true;
                for (i, l) in idx.iter().enumerate() {
                    let pos = if vertical { start + i * SIZE } else { start + i };
                    let cell = w.board[pos];
                    if cell != 0 {
                        ok &= letter_of(cell) == *l;
                    } else if let Some(k) = rack.iter().position(|k| k == l) {
                        rack.remove(k);
                        put.push((pos, *l, false));
                    } else if let Some(k) = rack.iter().position(|k| *k == lang.blank()) {
                        rack.remove(k);
                        put.push((pos, *l, true));
                    } else {
                        ok = false;
                    }
                }
                if !ok || put.is_empty() {
                    continue;
                }
                if let Ok((ev, _)) = w.own_play(w.me, &put) {
                    if best.as_ref().is_none_or(|b| ev.points > b.0) {
                        let text: Vec<String> = put
                            .iter()
                            .map(|p| format!("{}.{}.{}{}", p.0 / SIZE, p.0 % SIZE, lang.letters[p.1 as usize], if p.2 { "*" } else { "" }))
                            .collect();
                        best = Some((ev.points, text.join(",")));
                    }
                }
            }
        }
    }
    best
}

fn greedy(g: &mut [Words; 2], max: usize) {
    for _ in 0..max {
        if g[0].result.is_some() {
            return;
        }
        let p = g[0].to_move as usize;
        let choice = best(&g[p]).map_or("pass".to_string(), |b| b.1);
        send(g, p, &choice).unwrap_or_else(|e| panic!("{e}: {choice}"));
    }
    panic!("the game did not end");
}

fn tiny() -> (&'static Lang, Arc<List>) {
    let l = lang_by_code(0).unwrap();
    (l, list_for(l).unwrap())
}

fn board_with(l: &Lang, rows: &[(usize, &str)]) -> Vec<Cell> {
    let mut b = vec![0; CELLS];
    for (start, w) in rows {
        for (i, c) in w.chars().enumerate() {
            b[start + i] = l.index(c).unwrap() + 1;
        }
    }
    b
}

fn put(l: &Lang, start: usize, step: usize, w: &str) -> Vec<Put> {
    w.chars().enumerate().map(|(i, c)| (start + i * step, l.index(c).unwrap(), false)).collect()
}

#[test]
fn the_premium_squares_are_even_and_the_middle_counts_double() {
    for p in 0..CELLS {
        let (r, c) = (p / SIZE, p % SIZE);
        assert_eq!(premium(p), premium(c * SIZE + r), "diagonal {p}");
        assert_eq!(premium(p), premium(r * SIZE + SIZE - 1 - c), "mirror {p}");
        assert_eq!(premium(p), premium((SIZE - 1 - r) * SIZE + c), "mirror {p}");
    }
    assert_eq!(premium(CENTRE), b'D');
    assert_eq!((0..CELLS).filter(|p| premium(*p) == b'T').count(), 4);
}

#[test]
fn every_language_has_one_hundred_tiles_and_the_right_letters() {
    for l in langs() {
        assert_eq!(l.counts.iter().sum::<u16>(), 100, "{}", l.key);
        assert_eq!(l.letters.len(), l.values.len());
        assert_eq!(l.counts.len(), l.letters.len() + 1);
    }
    let da = langs().iter().find(|l| l.key == "da").unwrap();
    assert!(['Æ', 'Ø', 'Å'].iter().all(|c| da.letters.contains(c)));
}

#[test]
fn scoring_counts_premiums_only_for_new_tiles_and_cross_words() {
    let (l, list) = tiny();
    // CAT on the middle row, columns 5-7: the middle square doubles the word.
    let first = put(l, 6 * SIZE + 5, 1, "CAT");
    let e = evaluate(l, &list, &vec![0; CELLS], &first).ok().unwrap();
    assert_eq!(e.points, (3 + 1 + 1) * 2);
    // Next, TO down from the T (row 6, col 7): O lands on row 7, column 7, a triple letter.
    let board = board_with(l, &[(6 * SIZE + 5, "CAT")]);
    let e = evaluate(l, &list, &board, &[(7 * SIZE + 7, l.index('O').unwrap(), false)]).ok().unwrap();
    assert_eq!(e.words, vec![("TO".to_string(), 4)]);
    // A blank scores nothing.
    let e = evaluate(l, &list, &board, &[(7 * SIZE + 7, l.index('O').unwrap(), true)]).ok().unwrap();
    assert_eq!(e.points, 1);
    // A cross word: ON under the A... A(6,6) with N at (7,6) and O at (7,5)? -> row word "ON" and column words "CO", "AN".
    let e = evaluate(l, &list, &board, &[(7 * SIZE + 5, l.index('O').unwrap(), false), (7 * SIZE + 6, l.index('N').unwrap(), false)]);
    assert!(e.is_err(), "CO is not in the test list");
}

#[test]
fn bad_moves_are_refused_with_a_reason() {
    let (l, list) = tiny();
    let empty = vec![0; CELLS];
    let why = |b: &[Cell], p: &[Put]| evaluate(l, &list, b, p).err().unwrap().msg;
    assert_eq!(why(&empty, &put(l, 0, 1, "CAT")), "The first word must cover the middle square");
    assert_eq!(why(&empty, &put(l, 6 * SIZE + 5, 1, "CXT")), "A word is not in the word list");
    assert_eq!(why(&empty, &[(CENTRE, 0, false)]), "A word has at least two letters");
    let mut diagonal = put(l, CENTRE, 1, "AT");
    diagonal[1].0 = CENTRE + SIZE + 1;
    assert_eq!(why(&empty, &diagonal), "Place the tiles in one row or one column");
    let board = board_with(l, &[(6 * SIZE + 5, "CAT")]);
    assert_eq!(why(&board, &put(l, 0, 1, "AT")), "The word must touch the tiles on the board");
    let gap = [(6 * SIZE + 8, l.index('S').unwrap(), false), (6 * SIZE + 10, l.index('E').unwrap(), false)];
    assert_eq!(why(&board, &gap), "The tiles must make one word without gaps");
    assert_eq!(why(&board, &[(6 * SIZE + 5, 0, false)]), "A tile is not on a free square");
}

#[test]
fn seven_tiles_earn_the_bonus() {
    let (l, list) = tiny();
    // TREASON through the middle, from column 3 to 9: the middle square doubles it, column 3 is a letter premium.
    let e = evaluate(l, &list, &vec![0; CELLS], &put(l, 6 * SIZE + 3, 1, "TREASON")).ok().unwrap();
    let plain: i32 = "TREASON".chars().map(|c| l.value(l.index(c).unwrap())).sum();
    // Columns 3 and 9 are double letters (T and N), column 6 the middle (word x2).
    assert_eq!(e.points, (plain + 2) * 2 + BONUS);
}

#[test]
fn both_bags_are_separate_and_the_draw_depends_on_both_secrets() {
    let g = start("test");
    // The challenger has seven tiles at once; the other draws with the first move.
    assert_eq!((g[0].rack.len(), g[1].rack.len()), (7, 0));
    let mut g = g;
    let play = best(&g[0]).map_or("pass".into(), |b| b.1);
    send(&mut g, 0, &play).unwrap();
    assert_eq!(g[1].rack.len(), 7);
    assert_eq!((g[0].rl, g[1].rl), ([7, 7], [7, 7]), "both sides know the counts");
    assert_eq!(g[0].bagn, g[1].bagn);
    assert!(g[0].bagn[0] < 93 && g[0].bagn[1] == 93);
    // The same inputs draw the same tiles; another value of the other chain does not.
    let l = lang_by_code(0).unwrap();
    let go = |seed: u8, v: u8| {
        let (mut bag, mut rack) = (l.counts.clone(), Vec::new());
        draw(&[seed; 32], 1, 0, 0, &[v; 16], &mut bag, &mut rack, 7);
        rack
    };
    assert_eq!(go(1, 1), go(1, 1));
    assert!((0..20).any(|v| go(1, v) != go(1, 1)), "their value counts");
    assert!((0..20).any(|s| go(s, 1) != go(1, 1)), "our secret counts");
    // Evenness: E is the commonest letter by far, and nothing is drawn that the bag does not hold.
    let mut seen = vec![0u32; l.counts.len()];
    for s in 0..400u16 {
        let (mut bag, mut rack) = (l.counts.clone(), Vec::new());
        draw(&[(s % 251) as u8; 32], s as u32, (s % 2) as u8, 0, &[(s / 7) as u8; 16], &mut bag, &mut rack, 100);
        assert_eq!(bag.iter().sum::<u16>(), 0, "all 100 tiles come out exactly once");
        let mut counts = vec![0u16; l.counts.len()];
        rack.iter().for_each(|k| counts[*k as usize] += 1);
        assert_eq!(counts, l.counts);
        rack[..7].iter().for_each(|k| seen[*k as usize] += 1);
    }
    let e = l.index('E').unwrap() as usize;
    assert!(seen[e] > seen[l.index('Z').unwrap() as usize] * 4, "{seen:?}");
}

#[test]
fn what_the_other_side_sees_holds_no_tiles_of_ours() {
    let mut g = start("test");
    let play = best(&g[0]).unwrap().1;
    send(&mut g, 0, &play).unwrap();
    let v = g[1].view(1);
    let mine: Vec<String> = serde_json::from_value(v["rack"].clone()).unwrap();
    assert_eq!(mine.len(), 7);
    assert_eq!(v["rack_n"], 7);
    // Their view of the other's rack is a count only.
    assert!(v.get("rack_other").is_none());
    // Their saved state has our value chain's public part, not our seed.
    let theirs = serde_json::to_string(&g[1]).unwrap();
    let ours_seed = g[0].seed.unwrap();
    let hex = |s: &[u8]| s.iter().map(|b| format!("{b:02x}")).collect::<String>();
    assert!(!theirs.contains(&hex(&ours_seed)));
    assert!(!theirs.contains(&serde_json::to_string(&ours_seed.to_vec()).unwrap()));
}

#[test]
fn a_whole_game_ends_with_a_reveal_and_both_sides_agree() {
    let mut g = start("test");
    greedy(&mut g, 600);
    assert_eq!(g[0].result, g[1].result);
    assert_eq!(g[0].score, g[1].score);
    assert!(g[0].fin[0].is_some() && g[0].fin[1].is_some() && g[1].fin[0].is_some() && g[1].fin[1].is_some());
    assert_eq!(g[0].fin, g[1].fin, "both sides know both racks at the end");
    assert_eq!(g[0].board, g[1].board);
    assert_eq!(g[0].turn(), None);
    // The racks counted are the real ones.
    assert_eq!(g[0].fin[0].as_ref().unwrap(), &g[0].rack);
    assert_eq!(g[1].fin[1].as_ref().unwrap(), &g[1].rack);
}

#[test]
fn passing_six_times_ends_the_game_and_swapping_is_checked_at_the_end() {
    let mut g = start("test");
    // A swap first: three tiles of our own rack back into our own bag.
    let letters: String = g[0].rack[..3].iter().map(|k| g[0].lang().unwrap().letters.get(*k as usize).copied().unwrap_or('?')).collect();
    let letters = letters.replace(|c: char| c == '?', "?");
    send(&mut g, 0, &format!("swap:{letters}")).unwrap();
    assert_eq!(g[0].rack.len(), 7);
    assert_eq!(g[0].bagn[0], g[1].bagn[0], "a swap leaves the bag as it was");
    let before = g[0].bagn[0];
    // The swap and four passes make five turns without points.
    for i in 0..4 {
        send(&mut g, (1 - i % 2) as usize, "pass").unwrap();
    }
    assert!(g[0].result.is_none());
    send(&mut g, 1, "pass").unwrap();
    assert!(g[0].result.is_some() && g[1].result.is_some(), "the sixth turn without points ends it and the other side reveals");
    assert_eq!(g[0].score, g[1].score);
    assert_eq!(before, g[0].bagn[0]);
}

#[test]
fn a_tile_that_was_never_in_the_rack_is_caught_at_the_reveal() {
    let mut g = start("test");
    let l = lang_by_code(0).unwrap();
    // The cheater (player 0) swaps a real rack tile for the letters of a good word and plays it.
    let want: Vec<u8> = "TREASON".chars().map(|c| l.index(c).unwrap()).collect();
    g[0].rack = want;
    let play = best(&g[0]).unwrap();
    assert!(play.0 > 40, "the cheater plays all seven: {}", play.1);
    // Nothing shows during the game.
    send(&mut g, 0, &play.1).unwrap();
    let mut caught = Ok(());
    for i in 0..6 {
        caught = send(&mut g, 1 - i % 2, "pass");
        if caught.is_err() {
            break;
        }
    }
    assert!(caught.is_err(), "the replay of the seed shows a tile that was not in the rack");
    assert!(g[1].result.is_none() || g[0].result.is_none());
}

#[test]
fn a_wrong_seed_in_a_reveal_is_refused() {
    let mut g = start("test");
    for i in 0..5 {
        send(&mut g, i % 2, "pass").unwrap();
    }
    g[1].seed = Some([99; 32]);
    let m = g[1].compose(CTX, 1, "pass", &mut |_| {});
    // The sixth pass is made by player 1 (turns 0,1,0,1,0,1): its reveal carries another seed.
    let m = m.unwrap();
    assert!(g[0].apply(CTX, 1, &m).is_err(), "the seed does not match the chain value sent at the start");
}

#[test]
fn moves_that_break_the_rules_are_ignored_and_change_nothing() {
    let mut g = start("test");
    let play = best(&g[0]).unwrap().1;
    let m = g[0].compose(CTX, 0, &play, &mut |_| {}).unwrap();
    let before = serde_json::to_string(&g[1]).unwrap();
    // A word that is not in the list: change a tile's letter in the message.
    let mut bad = m.clone();
    bad[fair::LINK + 2 + 1] = (bad[fair::LINK + 2 + 1] + 1) % 26;
    assert!(g[1].apply(CTX, 0, &bad).is_err());
    // A value that does not follow the chain.
    let mut chain = m.clone();
    chain[0] ^= 1;
    assert!(g[1].apply(CTX, 0, &chain).is_err());
    // More tiles than one bag holds: three Q.
    let q = lang_by_code(0).unwrap().index('Q').unwrap();
    let mut many = m[..fair::LINK].to_vec();
    many.extend([PLAY, 3, CENTRE as u8, q, CENTRE as u8 + 1, q, CENTRE as u8 + 2, q]);
    assert!(g[1].apply(CTX, 0, &many).is_err());
    assert_eq!(before, serde_json::to_string(&g[1]).unwrap(), "nothing changed");
    // The real one works once and not twice, and the other side cannot move out of turn.
    g[1].apply(CTX, 0, &m).unwrap();
    assert!(g[1].apply(CTX, 0, &m).is_err());
    assert!(g[0].apply(CTX, 1, &m).is_err());
    assert!(g[0].compose(CTX, 0, "pass", &mut |_| {}).is_err(), "not our turn");
}

#[test]
fn we_cannot_play_tiles_we_do_not_hold_or_swap_a_small_bag() {
    let mut g = start("test");
    let l = lang_by_code(0).unwrap();
    g[0].rack = vec![l.index('A').unwrap(); 7];
    let err = g[0].compose(CTX, 0, "6.6.Z,6.7.Z", &mut |_| {});
    assert!(err.is_err());
    let _ = g[0].view(0);
    let preview = g[0].preview(0, "6.5.Z,6.6.Z").unwrap();
    assert_eq!(preview["valid"], false);
    assert_eq!(preview["problem"], "You do not have those tiles");
    g[0].bagn[0] = 3;
    assert!(g[0].compose(CTX, 0, "swap:A", &mut |_| {}).is_err(), "too few tiles in the bag");
}

#[test]
fn a_different_word_list_blocks_the_accept() {
    set_word_list("en", "AT\nTO\nIT\n").unwrap();
    let mut a = Words::default();
    let c = a.open(CTX, "en", &mut rng(1)).unwrap();
    set_word_list("en", "AT\nTO\nIT\nON\n").unwrap();
    let mut b = Words::default();
    b.opened(CTX, &c).unwrap();
    assert!(b.mismatch);
    assert_eq!(b.view(1)["accept"], false);
    assert_eq!(b.compose(CTX, 1, "accept", &mut rng(2)), Err("Your word list is not the same as your friend's"));
    assert_eq!(set_word_list("xx", "AT"), Err("Unknown language"));
    // No list at all for Danish unless one is loaded.
    assert!(languages().iter().any(|l| l.0 == "test"));
}
