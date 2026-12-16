use super::*;

/// A position: (point, checkers) of the mover and of the other, each from its
/// own side. Checkers not listed are off the board.
fn board(mine: &[(u8, u8)], theirs: &[(u8, u8)]) -> Pts {
    let side = |list: &[(u8, u8)]| {
        let mut s = [0u8; 26];
        for &(point, n) in list {
            s[point as usize] += n;
        }
        s[0] += CHECKERS - list.iter().map(|x| x.1).sum::<u8>();
        s
    };
    [side(mine), side(theirs)]
}

fn next(pts: &Pts, roll: [u8; 2], steps: &[Step]) -> Vec<Step> {
    let mut n = turn(pts, 0, roll, steps).expect("allowed").next;
    n.sort_unstable();
    n
}

#[test]
fn the_start_and_the_first_moves() {
    let pts = [start(), start()];
    assert_eq!(pts[0].iter().sum::<u8>(), CHECKERS);
    // 6-1: from 24 the 6 is free, but 6-6 is the other side's point 19.
    assert!(next(&pts, [6, 1], &[]).contains(&(13, 6)));
    assert!(!next(&pts, [5, 1], &[]).contains(&(24, 5)), "five points of theirs stand there");
    let t = turn(&pts, 0, [3, 1], &[(8, 3), (6, 1)]).unwrap();
    assert!(t.done && t.left.is_empty() && t.next.is_empty());
    assert_eq!((t.pts[0][5], t.pts[0][8], t.pts[0][6]), (2, 2, 4));
    assert!(!turn(&pts, 0, [3, 1], &[(8, 3)]).unwrap().done, "one die is not enough");
    assert!(turn(&pts, 0, [3, 1], &[(8, 4)]).is_none(), "not a die of this roll");
    assert!(turn(&pts, 0, [3, 1], &[(8, 3), (8, 3)]).is_none(), "a die used twice");
    // Doubles are four steps.
    assert!(turn(&pts, 0, [2, 2], &[(13, 2), (11, 2), (6, 2), (6, 2)]).unwrap().done);
}

#[test]
fn a_hit_goes_to_the_bar_and_must_come_back_first() {
    let pts = board(&[(13, 1)], &[(15, 1), (6, 5)]);
    // Their point 15 is our point 10.
    let t = turn(&pts, 0, [3, 1], &[(13, 3)]).unwrap();
    assert_eq!((t.pts[0][10], t.pts[1][15], t.pts[1][25]), (1, 0, 1));
    // On the bar: nothing else moves until the checker is in again. Their
    // points 1-5 are closed to us, so only the 6 gets in.
    let barred = board(&[(25, 1), (13, 2)], &[(1, 2), (2, 2), (3, 2), (4, 2), (5, 2)]);
    assert_eq!(next(&barred, [6, 5], &[]), vec![(25, 6)]);
    // A closed home board: nothing to do, the turn is done at once.
    let closed = board(&[(25, 1), (13, 2)], &[(1, 2), (2, 2), (3, 2), (4, 2), (5, 2), (6, 2)]);
    let t = turn(&closed, 0, [6, 5], &[]).unwrap();
    assert!(t.done && t.next.is_empty());
}

#[test]
fn both_dice_when_possible_else_the_larger() {
    // One checker, and their points stop it after one step of either die:
    // 13-6=7 and 13-5=8 are free, but 13-11=2 is closed. Only one die can be
    // used: the 6.
    let pts = board(&[(13, 1)], &[(23, 2), (5, 2)]);
    assert_eq!(next(&pts, [6, 5], &[]), vec![(13, 6)]);
    assert!(turn(&pts, 0, [6, 5], &[(13, 5)]).is_none());
    assert!(turn(&pts, 0, [6, 5], &[(13, 6)]).unwrap().done);
    // Our points 2 and 1 are closed. With 6-1 the 6 can move neither before
    // nor after the 1, so the 1 alone is the turn.
    let pts = board(&[(8, 1)], &[(23, 2), (24, 2)]);
    assert_eq!(next(&pts, [6, 1], &[]), vec![(8, 1)]);
    // The smaller die is the only one that can be used: it is allowed.
    assert!(turn(&pts, 0, [6, 1], &[(8, 1)]).unwrap().done);
    // Our point 4 is closed, so neither 10-6 nor 7-3 is there.
    let pts = board(&[(10, 1), (7, 1)], &[(21, 2)]);
    let first = next(&pts, [6, 3], &[]);
    assert!(!first.contains(&(10, 6)) && !first.contains(&(7, 3)), "{first:?}");
    assert!(first.contains(&(10, 3)) && first.contains(&(7, 6)));
}

#[test]
fn a_step_that_would_waste_the_other_die_is_not_offered() {
    // Our point 10 is closed: the 2 cannot go first, only after the 1.
    let pts = board(&[(12, 1)], &[(15, 2)]);
    assert_eq!(next(&pts, [2, 1], &[]), vec![(12, 1)], "the 1 first");
    let t = turn(&pts, 0, [2, 1], &[(12, 1)]).unwrap();
    assert_eq!(t.next, vec![(11, 2)]);
    assert!(!t.done);
}

#[test]
fn doubles_use_as_many_as_can_be_used() {
    let pts = board(&[(20, 1)], &[(17, 2)]);
    // Our 8 is closed: 20-4-4 = 12, then 8 is blocked.
    let t = turn(&pts, 0, [4, 4], &[(20, 4), (16, 4)]).unwrap();
    assert!(t.done);
    assert_eq!(t.left, vec![4, 4]);
    assert!(!turn(&pts, 0, [4, 4], &[(20, 4)]).unwrap().done);
}

#[test]
fn bearing_off() {
    // One checker outside home: no bearing off yet.
    let out = board(&[(7, 1), (3, 2)], &[(1, 2)]);
    assert!(!next(&out, [3, 5], &[]).iter().any(|s| s.0 == 3 && s.1 == 3));
    // After bringing it home the other die may bear off.
    assert!(turn(&out, 0, [3, 5], &[(7, 5), (3, 3)]).unwrap().done);
    // A larger die takes only the farthest checker.
    let home = board(&[(4, 1), (2, 1)], &[(1, 2)]);
    let n = next(&home, [6, 5], &[]);
    assert!(n.contains(&(4, 6)) && !n.contains(&(2, 6)), "{n:?}");
    // The exact point.
    assert!(next(&home, [2, 1], &[]).contains(&(2, 2)));
    // The last checkers off: the game is won, whatever is left of the dice.
    let last = board(&[(2, 1)], &[(1, 2)]);
    for steps in [&[(2, 6)][..], &[(2, 1), (1, 6)][..]] {
        let t = turn(&last, 0, [6, 1], steps).unwrap();
        assert!(t.done && won(&t.pts, 0), "{steps:?}");
    }
    // A hit while bearing off sends the checker all the way back.
    let hit = board(&[(25, 1), (6, 1)], &[(5, 2)]);
    assert_eq!(next(&hit, [1, 2], &[]).iter().map(|s| s.0).collect::<Vec<_>>(), vec![25, 25]);
}

#[test]
fn gammon_when_the_loser_has_none_off() {
    let mut g = Backgammon { accepted: true, pts: board(&[], &[(6, 15)]), ..Default::default() };
    assert_eq!(g.winner(), Some(0));
    assert_eq!(g.view(0)["gammon"], true);
    assert_eq!(g.view(1)["off"], json!([0, 15]));
    g.pts = board(&[], &[(6, 14)]);
    assert_eq!(g.view(0)["gammon"], false);
}

#[test]
fn the_dice_are_even_and_the_first_roll_is_never_a_double() {
    let mut counts = [0u32; 6];
    let mut doubles = 0;
    for i in 0..20_000u32 {
        let (a, b) = ([(i % 251) as u8; fair::LINK], [(i / 251) as u8; fair::LINK]);
        assert_ne!(dice(i, 0, &a, &b)[0], dice(i, 0, &a, &b)[1]);
        let d = dice(i, 3, &a, &b);
        counts[d[0] as usize - 1] += 1;
        counts[d[1] as usize - 1] += 1;
        doubles += u32::from(d[0] == d[1]);
    }
    assert!(counts.iter().all(|c| (6_300..7_100).contains(c)), "{counts:?}");
    assert!((3_000..3_700).contains(&doubles), "{doubles}");
}

#[test]
fn random_games_keep_every_checker_and_end() {
    let mut r = 12345u64;
    let mut pick = |n: usize| {
        r ^= r << 13;
        r ^= r >> 7;
        r ^= r << 17;
        (r % n as u64) as usize
    };
    for game in 0..200 {
        let mut pts = [start(), start()];
        let mut p = 0;
        for turns in 0.. {
            assert!(turns < 2_000, "game {game} does not end");
            let roll = [pick(6) as u8 + 1, pick(6) as u8 + 1];
            let mut steps = Vec::new();
            loop {
                let t = turn(&pts, p, roll, &steps).unwrap();
                if t.done {
                    // No more dice were usable in any order than were used.
                    let dice = if roll[0] == roll[1] { vec![roll[0]; 4] } else { roll.to_vec() };
                    assert!(won(&t.pts, p) || steps.len() == best(&pts, p, &dice), "game {game}");
                    pts = t.pts;
                    break;
                }
                steps.push(t.next[pick(t.next.len())]);
            }
            for side in &pts {
                assert_eq!(side.iter().sum::<u8>(), CHECKERS);
            }
            assert!((1..25).all(|i| pts[0][i] == 0 || pts[1][25 - i] == 0), "two colours on a point");
            if won(&pts, p) {
                break;
            }
            p = 1 - p;
        }
    }
}
