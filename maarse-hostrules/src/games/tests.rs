use super::*;

const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const C: &str = "cccccccccccccccccccccccccccccccc";

/// One side: its address, its saved games and a seeded random source.
struct Side {
    addr: &'static str,
    store: String,
    now: u64,
    seed: u8,
}

struct Reply {
    v: Value,
}

impl Reply {
    fn sent(&self) -> Vec<String> {
        self.v["send"].as_array().unwrap().iter().map(|m| m["text"].as_str().unwrap().to_string()).collect()
    }
    fn one(&self) -> String {
        assert_eq!(self.v["ok"], true, "{}", self.v);
        let s = self.sent();
        assert_eq!(s.len(), 1, "{}", self.v);
        s[0].clone()
    }
    fn games(&self) -> Vec<Value> {
        self.v["games"].as_array().unwrap().clone()
    }
}

impl Side {
    fn new(addr: &'static str, seed: u8) -> Side {
        Side { addr, store: String::new(), now: 1_000_000_000, seed }
    }

    fn ask(&mut self, mut request: Value) -> Reply {
        self.now += 1;
        request["now"] = self.now.into();
        let seed = &mut self.seed;
        let mut rng = |b: &mut [u8]| {
            for x in b {
                *seed = seed.wrapping_mul(33).wrapping_add(17);
                *x = *seed;
            }
        };
        let h = handle(&self.store, &request.to_string(), &mut rng);
        if let Some(s) = h.store {
            self.store = s;
        }
        Reply { v: serde_json::from_str(&h.response).unwrap() }
    }

    fn receive(&mut self, from: &str, text: &str) -> Reply {
        self.ask(json!({ "op": "receive", "peer": from, "text": text }))
    }

    fn challenge(&mut self, to: &str, game: &str, choice: &str) -> String {
        self.ask(json!({ "op": "challenge", "peer": to, "game": game, "choice": choice })).one()
    }

    fn game(&mut self) -> Value {
        self.ask(json!({ "op": "list" })).games()[0].clone()
    }

    fn act(&mut self, op: &str, peer: &str, choice: &str) -> Reply {
        let id = self.game()["id"].as_str().unwrap().to_string();
        self.ask(json!({ "op": op, "peer": peer, "id": id, "choice": choice }))
    }

    fn status(&mut self) -> String {
        self.game()["status"].as_str().unwrap().to_string()
    }
}

/// A challenges B to `game`; returns both sides with the challenge delivered.
fn pair(game: &str, choice: &str) -> (Side, Side) {
    let (mut a, mut b) = (Side::new(A, 3), Side::new(B, 91));
    let c = a.challenge(B, game, choice);
    b.receive(A, &c);
    assert_eq!((a.status(), b.status()), ("offered".into(), "invited".into()));
    (a, b)
}

/// `from` plays `choice` and `to` receives it; returns what `to` sends back.
fn turn(from: &mut Side, to: &mut Side, choice: &str) -> Vec<String> {
    let m = from.act("move", to.addr, choice).one();
    to.receive(from.addr, &m).sent()
}

/// Changes the decoded bytes of a message.
fn tamper(text: &str, f: impl FnOnce(&mut Wire)) -> String {
    let mut w = parse_text(text).unwrap();
    f(&mut w);
    message(&w)
}

#[test]
fn four_in_a_row_to_a_win() {
    let (mut a, mut b) = pair("four", "");
    assert!(!a.act("move", B, "0").v["ok"].as_bool().unwrap(), "the challenged player starts");
    for i in 0..3 {
        turn(&mut b, &mut a, "3");
        assert_eq!((a.status(), b.status()), ("your_turn".into(), "waiting".into()), "round {i}");
        turn(&mut a, &mut b, "4");
    }
    turn(&mut b, &mut a, "3");
    assert_eq!((a.status(), b.status()), ("lost".into(), "won".into()));
    assert_eq!(a.game()["board"]["line"].as_array().unwrap().len(), 4);
    assert_eq!(a.game()["board"]["cells"].as_str().unwrap().matches('m').count(), 3);
    assert!(!a.act("move", B, "0").v["ok"].as_bool().unwrap());
}

#[test]
fn four_diagonal_draw_and_full_column() {
    let (mut a, mut b) = pair("four", "");
    // A rising diagonal for the challenged player.
    for (p1, p0) in [("0", "1"), ("1", "2"), ("2", "3"), ("2", "3"), ("3", "6")] {
        turn(&mut b, &mut a, p1);
        turn(&mut a, &mut b, p0);
    }
    turn(&mut b, &mut a, "3");
    assert_eq!(b.status(), "won");

    // A full board without a line.
    let (mut a, mut b) = pair("four", "");
    let order = [0, 1, 0, 1, 0, 1, 1, 0, 1, 0, 1, 0, 2, 3, 2, 3, 2, 3, 3, 2, 3, 2, 3, 2, 4, 5, 4, 5, 4, 5, 5, 4, 5, 4, 5, 4, 6, 6, 6, 6, 6, 6];
    for (n, col) in order.iter().enumerate() {
        let (from, to) = if n % 2 == 0 { (&mut b, &mut a) } else { (&mut a, &mut b) };
        turn(from, to, &col.to_string());
        if n == 11 {
            let full = to.act("move", from.addr, "0");
            assert_eq!(full.v["error"], "That column is full");
        }
    }
    assert_eq!((a.status(), b.status()), ("draw".into(), "draw".into()));
}

#[test]
fn rock_paper_scissors_best_of_five() {
    let (mut a, mut b) = pair("rps", "r");
    assert_eq!(a.game()["board"]["chosen"], "r");
    assert!(b.game()["board"]["chosen"].is_null(), "the hidden choice is not known to the other side");
    // Round 1: paper beats rock.
    assert!(turn(&mut b, &mut a, "p").is_empty());
    assert_eq!(a.status(), "your_turn");
    assert_eq!(a.game()["board"]["theirs"], 1, "the challenger sees the round before revealing");
    assert_eq!(b.game()["board"]["theirs"], 0);
    // Reveal and hide the next choice in one message.
    assert!(turn(&mut a, &mut b, "s").is_empty());
    assert_eq!(b.game()["board"]["mine"], 1);
    // Round 2: a draw counts for nobody. Rounds 3 and 4: A wins.
    turn(&mut b, &mut a, "s");
    turn(&mut a, &mut b, "r");
    turn(&mut b, &mut a, "s");
    turn(&mut a, &mut b, "r");
    turn(&mut b, &mut a, "s");
    turn(&mut a, &mut b, "p");
    // Round 5 decides for A: the reveal goes out by itself.
    let back = turn(&mut b, &mut a, "r");
    assert_eq!(back.len(), 1);
    assert_eq!(a.status(), "won");
    b.receive(A, &back[0]);
    assert_eq!(b.status(), "lost");
    let board = b.game()["board"].clone();
    assert_eq!((board["mine"].as_u64(), board["theirs"].as_u64()), (Some(1), Some(3)));
    assert_eq!(board["rounds"].as_array().unwrap().len(), 5);
}

#[test]
fn every_message_is_short_and_readable() {
    let (mut a, mut b) = pair("rps", "r");
    let challenge = a.ask(json!({ "op": "again", "peer": B, "id": b.game()["id"], })).one();
    let mut texts = vec![challenge];
    texts.push(b.act("move", A, "p").one());
    a.receive(B, texts.last().unwrap());
    texts.push(a.act("move", B, "r").one());
    texts.push(a.act("resign", B, "").one());
    texts.push(Side::new(C, 5).challenge(A, "four", ""));
    for t in texts {
        // The most a forward secret message holds is 143 bytes.
        assert!(t.len() <= 120, "{} bytes: {t}", t.len());
        let line = t.split(MARK).next().unwrap();
        assert!(line.contains("Four in a row") || line.contains("Rock, paper, scissors"), "{line}");
    }
}

#[test]
fn another_sender_cannot_touch_a_game() {
    let (mut a, mut b) = pair("four", "");
    let m = b.act("move", A, "3").one();
    let before = a.store.clone();
    a.receive(C, &m);
    assert_eq!(a.store, before, "a move from somebody else is ignored");
    let resign = b.act("resign", A, "").one();
    a.receive(C, &resign);
    assert_eq!(a.status(), "offered", "and so is their giving up");
    a.receive(B, &resign);
    assert_ne!(a.status(), "offered");
}

#[test]
fn illegal_moves_do_not_count() {
    let (mut a, mut b) = pair("four", "");
    let good = b.act("move", A, "3").one();
    for bad in [
        tamper(&good, |w| w.payload = vec![7]),
        tamper(&good, |w| w.payload = vec![1, 2]),
        tamper(&good, |w| w.payload.clear()),
        tamper(&good, |w| w.prev[0] ^= 1),
        tamper(&good, |w| w.seq = 3),
    ] {
        a.receive(B, &bad);
        assert_eq!(a.status(), "offered");
        assert!(!a.game()["warning"].is_null());
    }
    a.receive(B, &good);
    assert_eq!(a.status(), "your_turn");
    assert!(a.game()["warning"].is_null());
    // Moving again out of turn, chained correctly onto the new state.
    let head: Store = serde_json::from_str(&b.store).unwrap();
    let again = tamper(&good, |w| {
        w.seq = 2;
        w.prev.copy_from_slice(&head.games[0].head[..PREV]);
    });
    a.receive(B, &again);
    assert_eq!(a.status(), "your_turn");
    assert_eq!(a.game()["warning"], "A move that is not allowed was ignored");
    assert_eq!(a.game()["board"]["cells"].as_str().unwrap().matches('t').count(), 1);
}

#[test]
fn history_cannot_be_rewritten() {
    let (mut a, mut b) = pair("four", "");
    let first = b.act("move", A, "3").one();
    a.receive(B, &first);
    turn(&mut a, &mut b, "0");
    let cells = a.game()["board"]["cells"].clone();
    // The same move number with another column.
    a.receive(B, &tamper(&first, |w| w.payload = vec![5]));
    assert_eq!(a.game()["board"]["cells"], cells);
    assert_eq!(a.game()["warning"], "A message that does not match this game was ignored");
}

#[test]
fn repeats_are_ignored_and_a_lost_message_can_be_sent_again() {
    let (mut a, mut b) = pair("four", "");
    let first = b.act("move", A, "3").one();
    a.receive(B, &first);
    let store = a.store.clone();
    assert!(a.receive(B, &first).sent().is_empty(), "a repeat (post office) changes and sends nothing");
    assert_eq!(a.store, store);
    // A's answer is lost; B asks for it again.
    let lost = a.act("move", B, "0").one();
    let ask = b.ask(json!({ "op": "again", "peer": A, "id": b_id(&first) })).one();
    let back = a.receive(B, &ask).sent();
    assert_eq!(back.len(), 1);
    assert_eq!(back[0], lost);
    b.receive(A, &back[0]);
    assert_eq!(b.status(), "your_turn");
    // Reading the same request again (a history) sends nothing more.
    let again = a.ask(json!({ "op": "receive", "peer": B, "text": ask, "ts": a.now })).sent();
    assert!(again.is_empty());
    // My own lost move, sent again, is applied once.
    let m = b.act("move", A, "4").one();
    let resent = b.ask(json!({ "op": "again", "peer": A, "id": b_id(&m) })).one();
    assert!(a.receive(B, &resent).sent().is_empty());
    a.receive(B, &m);
    assert_eq!(a.game()["board"]["cells"].as_str().unwrap().matches('t').count(), 2);
}

fn b_id(text: &str) -> String {
    id_text(parse_text(text).unwrap().id)
}

#[test]
fn a_lost_challenge_answer_and_a_lost_resignation() {
    let (mut a, mut b) = pair("rps", "r");
    b.act("move", A, "p").one();
    // B's answer is lost; A asks again.
    let ask = a.ask(json!({ "op": "again", "peer": B, "id": b.game()["id"] })).one();
    let back = b.receive(A, &ask).sent();
    assert_eq!(back.len(), 1);
    a.receive(B, &back[0]);
    assert_eq!(a.status(), "your_turn");
    // A gives up and the message is lost: B's next move gets it again.
    let (mut a, mut b) = pair("four", "");
    turn(&mut b, &mut a, "1");
    turn(&mut a, &mut b, "1");
    a.act("resign", B, "").one();
    let m = b.act("move", A, "2").one();
    let back = a.receive(B, &m).sent();
    assert_eq!(back.len(), 1);
    b.receive(A, &back[0]);
    assert_eq!((a.status(), b.status()), ("lost".into(), "won".into()));
}

#[test]
fn a_false_reveal_does_not_count() {
    let (mut a, mut b) = pair("rps", "r");
    turn(&mut b, &mut a, "p");
    let reveal = a.act("move", B, "s").one();
    // A modified app claims it had scissors after seeing paper.
    let lie = tamper(&reveal, |w| w.payload[0] = 2);
    b.receive(A, &lie);
    assert_eq!(b.status(), "waiting");
    assert_eq!(b.game()["board"]["theirs"], 0);
    assert_eq!(b.game()["warning"], "A move that is not allowed was ignored");
    // Leaving out the next commitment does not work either.
    b.receive(A, &tamper(&reveal, |w| w.payload.truncate(9)));
    assert_eq!(b.status(), "waiting");
    b.receive(A, &reveal);
    assert_eq!(b.status(), "your_turn");
    assert_eq!(b.game()["board"]["mine"], 1);
}

#[test]
fn the_challenge_hides_the_choice() {
    let texts: Vec<Wire> = ["r", "p", "s"]
        .iter()
        .enumerate()
        .map(|(i, c)| parse_text(&Side::new(A, i as u8 + 40).challenge(B, "rps", c)).unwrap())
        .collect();
    assert!(texts.iter().all(|w| w.payload.len() == 16));
    assert_ne!(texts[0].payload, texts[1].payload);
}

#[test]
fn decline_cancel_and_resign() {
    let (mut a, mut b) = pair("four", "");
    let no = b.act("decline", A, "").one();
    a.receive(B, &no);
    assert_eq!((a.status(), b.status()), ("declined".into(), "refused".into()));

    let (mut a, mut b) = pair("four", "");
    let never = a.act("resign", B, "").one();
    b.receive(A, &never);
    assert_eq!((a.status(), b.status()), ("cancelled".into(), "cancelled".into()));

    let (mut a, mut b) = pair("rps", "s");
    turn(&mut b, &mut a, "p");
    let quit = b.act("resign", A, "").one();
    a.receive(B, &quit);
    assert_eq!((a.status(), b.status()), ("won".into(), "lost".into()));
}

#[test]
fn a_cancel_that_overtakes_its_challenge() {
    let (mut a, mut b) = (Side::new(A, 3), Side::new(B, 4));
    let challenge = a.challenge(B, "four", "");
    let never = a.act("resign", B, "").one();
    b.receive(A, &never);
    b.receive(A, &challenge);
    assert!(b.ask(json!({ "op": "list" })).games().is_empty());
}

#[test]
fn a_removed_game_does_not_come_back_from_the_history() {
    let (mut a, mut b) = (Side::new(A, 3), Side::new(B, 4));
    let challenge = a.challenge(B, "four", "");
    b.receive(A, &challenge);
    assert!(!b.act("remove", A, "").v["ok"].as_bool().unwrap(), "only finished games");
    b.act("decline", A, "").one();
    b.act("remove", A, "");
    b.receive(A, &challenge);
    assert!(b.ask(json!({ "op": "list" })).games().is_empty());
}

#[test]
fn old_and_too_many_challenges_are_not_offered() {
    let mut b = Side::new(B, 4);
    let mut a = Side::new(A, 3);
    let old = Side::new(C, 55).challenge(B, "four", "");
    b.ask(json!({ "op": "receive", "peer": C, "text": old, "ts": 5 }));
    assert!(b.ask(json!({ "op": "list" })).games().is_empty());
    for _ in 0..MAX_INVITES {
        let c = a.challenge(B, "four", "");
        b.receive(A, &c);
    }
    assert!(!a.ask(json!({ "op": "challenge", "peer": B, "game": "four" })).v["ok"].as_bool().unwrap());
    // A modified app that sends more anyway.
    let extra = Side::new(A, 77).challenge(B, "four", "");
    b.receive(A, &extra);
    assert_eq!(b.ask(json!({ "op": "list" })).games().len(), MAX_INVITES);
}

#[test]
fn a_full_list_drops_invitations_before_games_in_progress() {
    let (_a, mut b) = pair("four", "");
    let real = b.game()["id"].as_str().unwrap().to_string();
    assert!(b.act("move", A, "3").v["ok"].as_bool().unwrap());
    // Many strangers, each with one invitation.
    for i in 0..MAX_GAMES + 5 {
        let from = format!("{i:032x}");
        let c = Side::new(C, i as u8).challenge(B, "four", "");
        b.receive(&from, &c);
    }
    let games = b.ask(json!({ "op": "list" })).games();
    assert_eq!(games.len(), MAX_GAMES);
    assert!(games.iter().any(|g| g["id"] == real.as_str() && g["peer"] == A));
}

#[test]
fn another_screen_playing_stops_this_one() {
    let (mut a, mut b) = pair("four", "");
    // Our own challenge seen in a history changes nothing.
    let challenge = a.ask(json!({ "op": "again", "peer": B, "id": b.game()["id"] })).one();
    a.ask(json!({ "op": "receive", "peer": B, "text": challenge, "outgoing": true }));
    assert_eq!(a.status(), "offered");
    // B's other screen answers: this one sees an own message it did not make.
    let mut other = Side::new(B, 9);
    other.store = b.store.clone();
    let m = other.act("move", A, "2").one();
    b.ask(json!({ "op": "receive", "peer": A, "text": m, "outgoing": true }));
    assert_eq!(b.status(), "elsewhere");
    assert!(!b.act("move", A, "1").v["ok"].as_bool().unwrap());
}

#[test]
fn garbage_is_harmless_and_unreadable_games_are_kept() {
    let mut a = Side::new(A, 3);
    for t in ["hello", " [mg1:]", "x [mg1:!!!!]", "x [mg1:AAAA]", "x [mg1:_______________]"] {
        assert!(a.receive(B, t).v["ok"].as_bool().unwrap(), "{t}");
    }
    assert!(a.ask(json!({ "op": "list" })).games().is_empty());
    a.store = "{broken".into();
    let r = a.ask(json!({ "op": "challenge", "peer": B, "game": "four" }));
    assert_eq!(r.v["ok"], false);
    assert_eq!(a.store, "{broken");
}

#[test]
fn base64_round_trip() {
    for n in 0..40u8 {
        let data: Vec<u8> = (0..n).map(|i| i.wrapping_mul(37).wrapping_add(n)).collect();
        assert_eq!(unb64(&b64(&data)), Some(data));
    }
}
