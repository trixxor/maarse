use super::*;

/// A position from FEN (tests only).
fn fen(text: &str) -> Pos {
    let mut parts = text.split_whitespace();
    let mut board = [0i8; 64];
    let (mut rank, mut file) = (7u8, 0u8);
    for c in parts.next().unwrap().chars() {
        match c {
            '/' => (rank, file) = (rank - 1, 0),
            '1'..='8' => file += c as u8 - b'0',
            _ => {
                let kind = ".PNBRQK".find(c.to_ascii_uppercase()).unwrap() as i8;
                board[(rank * 8 + file) as usize] = if c.is_ascii_uppercase() { kind } else { -kind };
                file += 1;
            }
        }
    }
    let white = parts.next().unwrap() == "w";
    let castle = parts.next().unwrap().chars().fold(0, |a, c| a | match c { 'K' => WK, 'Q' => WQ, 'k' => BK, 'q' => BQ, _ => 0 });
    let ep = parts.next().and_then(|s| (s.len() == 2).then(|| (s.as_bytes()[1] - b'1') * 8 + s.as_bytes()[0] - b'a'));
    let quiet = parts.next().map_or(0, |s| s.parse().unwrap());
    Pos { board, white, castle, ep, quiet }
}

fn perft(p: &Pos, depth: u32) -> u64 {
    if depth == 0 {
        return 1;
    }
    let moves = p.legal();
    if depth == 1 {
        return moves.len() as u64;
    }
    moves.into_iter().map(|m| perft(&p.after(m), depth - 1)).sum()
}

/// The six standard positions and their known leaf counts
/// (chessprogramming.org, "Perft Results").
const PERFT: [(&str, &[u64]); 6] = [
    ("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1", &[20, 400, 8_902, 197_281, 4_865_609]),
    ("r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1", &[48, 2_039, 97_862, 4_085_603]),
    ("8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1", &[14, 191, 2_812, 43_238, 674_624, 11_030_083]),
    ("r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1", &[6, 264, 9_467, 422_333, 15_833_292]),
    ("rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8", &[44, 1_486, 62_379, 2_103_487]),
    ("r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10", &[46, 2_079, 89_890, 3_894_594]),
];

#[test]
fn move_generation_matches_known_counts() {
    for (position, counts) in PERFT {
        let p = fen(position);
        for (i, want) in counts.iter().enumerate().take_while(|(_, n)| **n < 100_000) {
            assert_eq!(perft(&p, i as u32 + 1), *want, "{position} depth {}", i + 1);
        }
    }
    assert_eq!(fen(PERFT[0].0), Pos::start());
}

/// `cargo test --release -p maarse-hostrules deep_perft -- --ignored`
#[test]
#[ignore = "about 45 million positions; run in release"]
fn deep_perft() {
    for (position, counts) in PERFT {
        let p = fen(position);
        for (i, want) in counts.iter().enumerate() {
            assert_eq!(perft(&p, i as u32 + 1), *want, "{position} depth {}", i + 1);
        }
    }
}

const CTX: Ctx = Ctx { id: 1, seq: 1 };

/// Plays moves in turn from the start; panics on one that is refused.
fn game(moves: &str) -> Chess {
    let mut c = Chess::default();
    play(&mut c, moves);
    c
}

fn play(c: &mut Chess, moves: &str) {
    for m in moves.split_whitespace() {
        let who = c.to_move();
        c.compose(CTX, who, m, &mut |_| {}).unwrap_or_else(|e| panic!("{m}: {e}"));
    }
}

fn has(c: &Chess, m: &str) -> bool {
    c.replay().0.legal().iter().any(|x| x.text() == m)
}

#[test]
fn checkmate() {
    let c = game("f2f3 e7e5 g2g4 d8h4");
    assert_eq!(c.end(), Some((Some(0), "mate")), "black, the challenger, wins");
    assert_eq!(c.turn(), None);
    let v = c.view(1);
    assert_eq!(v["end"], "mate");
    assert_eq!(v["check"], 60, "white's own king, on e1");
    assert!(v["moves"].as_array().unwrap().is_empty());
}

#[test]
fn stalemate() {
    // The shortest known stalemate (Sam Loyd).
    let c = game("e2e3 a7a5 d1h5 a8a6 h5a5 h7h5 a5c7 a6h6 h2h4 f7f6 c7d7 e8f7 d7b7 d8d3 b7b8 d3h7 b8c8 f7g6 c8e6");
    assert_eq!(c.end(), Some((None, "stalemate")));
}

#[test]
fn castling_both_sides_and_when_it_is_not_allowed() {
    let mut c = game("e2e4 e7e5 g1f3 b8c6 f1c4 d7d6");
    assert!(has(&c, "e1g1"));
    play(&mut c, "e1g1 c8g4 a2a3 d8d7 a3a4");
    assert!(has(&c, "e8c8"));
    play(&mut c, "e8c8");
    let (p, _) = c.replay();
    assert_eq!((p.at(6), p.at(5), p.at(58), p.at(59)), (KING, ROOK, -KING, -ROOK));
    assert_eq!(p.castle, 0);
    // Not through an attacked square, not out of check, not after the king moved.
    let texts = |p: &Pos| p.legal().iter().map(|m| m.text()).collect::<Vec<_>>();
    let through = fen("r3k2r/8/8/8/8/5r2/8/R3K2R w KQkq - 0 1");
    assert!(!texts(&through).contains(&"e1g1".into()) && texts(&through).contains(&"e1c1".into()));
    let checked = fen("r3k2r/8/8/8/8/4r3/8/R3K2R w KQkq - 0 1");
    assert!(!texts(&checked).contains(&"e1g1".into()) && !texts(&checked).contains(&"e1c1".into()));
    // b1 may be attacked when castling long.
    let b1 = fen("4k3/8/8/8/8/1r6/8/R3K3 w Q - 0 1");
    assert!(texts(&b1).contains(&"e1c1".into()));
    let moved = game("e2e4 e7e5 g1f3 b8c6 f1c4 g8f6 e1e2 a7a6 e2e1 a6a5");
    assert!(!has(&moved, "e1g1"));
}

#[test]
fn en_passant_only_at_once() {
    let mut c = game("e2e4 a7a6 e4e5 d7d5");
    assert!(has(&c, "e5d6"));
    let mut late = c.clone();
    play(&mut late, "a2a3 a6a5");
    assert!(!has(&late, "e5d6"));
    play(&mut c, "e5d6");
    let (p, _) = c.replay();
    assert_eq!((p.at(43), p.at(35)), (PAWN, 0), "the passed pawn is gone");
}

#[test]
fn promotion_to_any_piece() {
    let c = game("h2h4 g7g5 h4g5 g8f6 g5g6 f6e4 g6g7 e4f6");
    for m in ["g7h8q", "g7h8r", "g7h8b", "g7h8n"] {
        assert!(has(&c, m), "{m}");
    }
    assert!(!has(&c, "g7h8"), "a piece must be chosen");
    let mut n = c.clone();
    play(&mut n, "g7h8n");
    assert_eq!(n.replay().0.at(63), KNIGHT);
}

#[test]
fn threefold_repetition_is_a_draw() {
    let mut c = game("g1f3 g8f6 f3g1 f6g8 g1f3 g8f6 f3g1");
    assert_eq!(c.end(), None, "the start has been there twice");
    play(&mut c, "f6g8");
    assert_eq!(c.end(), Some((None, "repetition")));
    // The right to castle is part of the position: the first time after 1. e4
    // e5 does not count with the later ones.
    let mut c = game("e2e4 e7e5 e1e2 e8e7 e2e1 e7e8 e1e2 e8e7 e2e1 e7e8");
    assert_eq!(c.end(), None);
    play(&mut c, "e1e2 e8e7");
    assert_eq!(c.end(), Some((None, "repetition")));
}

#[test]
fn fifty_quiet_moves_are_a_draw() {
    // 100 quiet half moves.
    let mut c = Chess::default();
    let mut seen = vec![Pos::start().key()];
    // Pieces wander by a fixed pseudo-random choice, so they get out; no
    // position comes a third time.
    let mut r = 7u64;
    for n in 0..100 {
        assert_eq!(c.end(), None, "after {n}");
        let (p, _) = c.replay();
        let quiet: Vec<(Move, Pos)> = p
            .legal()
            .into_iter()
            .map(|m| (m, p.after(m)))
            .filter(|(m, after)| p.at(m.from).abs() != PAWN && p.at(m.to) == 0 && !after.in_check(after.white) && seen.iter().filter(|k| **k == after.key()).count() < 2)
            .collect();
        r = r.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let (m, next) = quiet[(r >> 33) as usize % quiet.len()];
        seen.push(next.key());
        c.moves.push(m.pack());
    }
    assert_eq!(c.end(), Some((None, "fifty")));
}

#[test]
fn too_little_material_is_a_draw() {
    for dead in ["4k3/8/8/8/8/8/8/4K3 w - - 0 1", "4k3/8/8/8/8/8/8/3NK3 w - - 0 1", "2b1k3/8/8/8/8/8/8/4KB2 w - - 0 1"] {
        assert!(fen(dead).dead(), "{dead}");
    }
    for alive in ["4k3/8/8/8/8/8/4P3/4K3 w - - 0 1", "4k3/8/8/8/8/8/8/2NNK3 w - - 0 1", "1b2k3/8/8/8/8/8/8/4KB2 w - - 0 1", "4k3/8/8/8/8/8/8/R3K3 w - - 0 1"] {
        assert!(!fen(alive).dead(), "{alive}");
    }
}

#[test]
fn a_draw_is_offered_with_a_move() {
    let mut c = Chess::default();
    assert!(c.compose(CTX, 1, "draw", &mut |_| {}).is_err(), "nothing was offered");
    let bytes = c.compose(CTX, 1, "e2e4=", &mut |_| {}).unwrap();
    assert_eq!(bytes.len(), 2);
    assert_eq!(c.view(0)["offer"], true);
    assert_eq!(c.view(1)["offered"], true);
    assert!(c.compose(CTX, 1, "draw", &mut |_| {}).is_err(), "not your own offer");
    // Moving declines it.
    let mut declined = c.clone();
    play(&mut declined, "e7e5");
    assert!(declined.compose(CTX, 1, "draw", &mut |_| {}).is_err());
    assert_eq!(c.compose(CTX, 0, "draw", &mut |_| {}).unwrap(), vec![ACCEPT_DRAW]);
    assert_eq!((c.end(), c.turn()), (Some((None, "agreed")), None));
}

#[test]
fn the_board_is_turned_to_the_player() {
    let c = Chess::default();
    let (white, black) = (c.view(1), c.view(0));
    assert_eq!(&white["cells"].as_str().unwrap()[56..], "RNBQKBNR");
    assert_eq!(&black["cells"].as_str().unwrap()[56..], "rnbkqbnr");
    // e2-e4 as shown to white: from row 7 to row 5 from the top, column e.
    assert!(white["moves"].as_array().unwrap().contains(&json!([52, 36, "e2e4"])));
    assert_eq!(white["moves"].as_array().unwrap().len(), 20);
    assert!(black["moves"].as_array().unwrap().is_empty(), "not black's turn");
    // A move being considered is shown and changes nothing.
    let shown = c.preview(1, "e2e4").unwrap();
    assert_eq!(&shown["cells"].as_str().unwrap()[32..40], "....P...");
    assert!(c.preview(1, "e2e5").is_none() && c.preview(0, "e7e5").is_none());
    assert!(c.moves.is_empty());
}
