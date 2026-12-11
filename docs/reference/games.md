# Games between two contacts

> **Type:** reference (with the design of what is not built yet) · **Status:**
> source after 0.9.22, **not released**. Tested with unit tests, two hosts on one
> computer and a headless browser. Chess and Backgammon were also played a few
> moves on one real phone (Android app) against a host-made opponent.
> **Not tried over radio air.** · Source of truth: `maarse-hostrules/src/games/`.

Four in a row, Rock, paper, scissors (best of five), Chess, Backgammon and Tilewords, in the
Android app and the web client. How to play: [user page](../user/games.md).

## Where the parts are

| Part | File |
| --- | --- |
| Rules, protocol, saved games (no I/O) | `maarse-hostrules/src/games/` |
| Fair randomness for later games | `maarse-hostrules/src/games/fair.rs` |
| Web client's endpoint `POST /api/games` | `maarse-host/src/games.rs` |
| Android bridge to the same code | `maarse-android/src/lib.rs`, `Games.kt` |
| Boards | `maarse-client/index.html`, `android/app/src/main/java/dk/maarse/app/ui/GamesUi.kt` |

Both clients call one function with the saved games and one request, and show
what it answers. Neither decides anything about a game itself. The games are
saved before a message is sent.

There is no new packet type, companion command, firmware change or routing
change. A radio used as the node needs nothing new.

## A game message

A game message is an ordinary text in a direct message:

```text
Four in a row: my move [mg1:AQGCF2aYBQA-9fk7OTUF]
```

The readable line is what a client without games shows. The bytes (base64url)
are for the games; clients with games hide them. A message is at most 120
bytes.

| Bytes | Field |
| --- | --- |
| 1 | Kind: 0 challenge, 1 move, 2 no thanks, 3 give up (or take back). Bit 7: "send your answer again" |
| 1 | Game: 1 Four in a row, 2 Rock, paper, scissors, 3 Chess, 4 Backgammon, 5 Tilewords |
| 4 | Game ID (random, chosen by the challenger) |
| 2 | Moves only: number of the message in the game (the challenge is 0) |
| 6 | Moves only: first bytes of the hash of the state before this move |
| rest | The game's own bytes |

| Game | Challenge | Move |
| --- | --- | --- |
| Four in a row | nothing | column 0-6 (1 byte). The challenged player moves first; that move accepts |
| Chess | nothing | two bytes: from, to, promotion piece, and a bit "I offer a draw"; or the single byte `D` to accept a draw. The challenged player has white and moves first; that move accepts |
| Backgammon | the challenger's anchor (16 bytes) | the mover's 16-byte chain value and one byte per checker step (point x 8 + die); a turn with no legal step is the value alone. The challenger moves first. The challenged player's first message is the acceptance |
| Rock, paper, scissors | 16-byte commitment to the first choice | challenged player: choice (1 byte). Challenger: choice, 8-byte salt, 16-byte commitment to the next choice (no commitment when the match is over; this message is sent by itself) |

The state hash starts as SHA-256 over the game, its ID and the challenge, and
each move is hashed onto it with its number. The commitment is SHA-256 over the
game ID, the round, the choice and a random salt, cut to 16 bytes.

## Chess and Backgammon

Source: `maarse-hostrules/src/games/chess.rs` and `backgammon.rs`. The rules,
the draw rules (50 moves, threefold repetition, too few pieces, agreement),
the dice from both hash chains and the bar and bearing-off rules are all in
that code, not in the clients.

A move is built from several taps. The clients ask the shared rules about the
move so far with the request `preview` (`peer`, `id`, `choice` = the parts so
far, joined by commas). The answer carries `preview`, the board with those
parts made, and changes nothing in the saved game. Only "Send move" sends a
real `move`.

| | Chess | Backgammon |
| --- | --- | --- |
| Board JSON | `cells` (64 characters, our side at the bottom, upper case = white), `moves` (`[from, to, "e2e4"]`), `last`, `check`, `white`, `offer`, `offered`, `end` | `points` (24 numbers, positive = ours), `bar`, `off`, `accept`, `dice`, `left`, `steps` (`[from, die, to]`), `done`, `last`, `gammon` |
| Parts of a move | one move text; a trailing `=` offers a draw | `from.die`, one per checker step; `pass` when nothing can move |
| Other `move` choices | `draw` accepts a draw offer | `accept` accepts the challenge |

Both clients keep only what is picked and not yet sent, and drop it whenever
the board changes. The tap logic of the Android app is in `GameModel.kt`
(`GameBoards`, with unit tests); the drawing is in `GamesUi.kt`.

## Tilewords (word tile game, code 5)

The visible name is Tilewords; the internal key is `words`. A 13 x 13 board with
its own premium squares; each player has their own 100-tile bag, drawn with the
fair scheme below. Moves are `row.col.LETTER` parts (`*` after the letter for a
blank), `swap:ABC`, `pass` or `accept`; the ending move is answered by an
automatic reveal of the seeds. Rules and wire format: `maarse-hostrules/src/games/words.rs`.

**Word lists ship with the program.** Danish (Stavekontrolden, MPL 1.1, 476,877 words) and
English (SCOWL size 60, 76,637 words) are embedded in the host (and maarse-server) and
are in the Android app's assets; sources, licences and the regeneration recipe are in
`third-party/wordlists/`. A list you put in `<language>.txt` (one word per line, for
example `da.txt`) under `words/` in the host's data folder, or in the Android app's
files folder, replaces the shipped list of that language and is read again when it
changes. A tiny test list (language `test`) is built in for testing. A game can be
started in each language that has a list. A fingerprint of the list travels in the
challenge; if the two lists differ, the game cannot be played. Letters and their
values are data in `maarse-hostrules/data/words/letters.json`.

## What counts

- A message counts only for the game with that ID **with the contact the node
  authenticated as its sender**. Channels are ignored.
- Each side checks every move itself: the right player's turn, the next number,
  the hash of the state, the game's rules, and for a reveal the commitment. A
  move that fails changes nothing and shows a warning.
- A repeated message is ignored. A different message under a number already
  used is ignored with a warning, so the history cannot be rewritten.
- **Lost messages:** "Send again" repeats the last message and asks the other
  side to repeat its answer. A game answers such a request at most once a
  minute. A lost "give up" is repeated when the other side moves.
- A "no thanks" or "take it back" that arrives before its challenge is
  remembered, so the challenge is not offered.
- A challenge older than 30 days is ignored, and at most 3 unanswered
  challenges per contact and direction are kept. At most 100 games are kept:
  finished ones are dropped first, then the oldest unanswered invitations.

## What cheating is and is not prevented

Prevented, also against a modified app:

- moving for the other player, or somebody else moving in your game;
- illegal moves, two moves in a row, moves after the end;
- changing or taking back a move already received;
- seeing the challenger's choice in Rock, paper, scissors before answering,
  and changing it after seeing the answer.

**Not** prevented:

- **help from a computer.** Four in a row is a solved game, and a chess
  program plays better than any person: a program can play for a player;
- **not answering.** A player who is about to lose, including a challenger who
  will not reveal, can leave the game unfinished. There is no clock;
- what a person does to their own saved games on their own device. It changes
  only what that device shows.

## Several screens

Games belong to the screen that plays them. The web client's games are kept by
the host that serves the page (`<data>/games/<node address>.json`), so all
browsers on that host share them. The Android app keeps its own, also when
connected to a host. When another screen or a linked device sends a move in a
game, this one shows "Played on your other screen" and stops.

A game does not move to a new phone or computer unless the data folder moves
with it.

## Limits of this version

- The web client needs a Må:rse host to serve the page's `/api/games`, also
  when the node is a radio on USB or Bluetooth.
- A move is taken in when a client is open, or later from the host's message
  history (the web client reads the latest 200). With history switched off, or
  a radio as the node and no client open, use "Send again".
- The notification for a move shows the readable line, in the device's
  language.

## Adding a game

1. A module in `maarse-hostrules/src/games/` that implements `Rules`.
2. A line in `KINDS` (code, name, one-line rules) and an arm in `Board`.
3. A board in `maarse-client/index.html` (`GM_BOARDS`) and in `GamesUi.kt`.
4. Translations in `i18n/`, tests including cheating attempts.

A move must fit one direct message with the readable line (about 140 bytes).

## Dice and hidden letters

`fair.rs` is implemented and tested. Backgammon uses it for the dice (below);
the hidden letters are a design only.

**Values.** At the start each player makes a secret seed and a chain of
16-byte values in which each value is the hash of the next. The first value
(the anchor) is sent when the game starts, and every later message carries the
next one. The receiver checks it against the previous value. So a player's
values are fixed from the start, and the next one cannot be known by anybody
else. A chain has 512 values, one per message of that player.

**A result** is drawn from a hash over the game ID, the draw number and one
value from each player, with rejection sampling so that all outcomes are
equally likely.

### Dice (Backgammon, built)

The dice of your turn mix the value in the other player's last message with
your own next, still unsent value. You see your dice when the message arrives;
the other player could not foresee them (your value was unknown) or choose them
(theirs was fixed); you could not choose them either. Your move carries your
value, so the other side computes the same dice and checks the move. No extra
messages.

The order at the start matters: the challenge carries the challenger's anchor;
the acceptance carries the other anchor and first value; the challenger moves
first. So each side has fixed its chain before it can compute any die.

### Hidden letters (a word game with one bag per player)

Each player's letters come from a hash over a second secret derived from the
same seed and the **other player's next value, sent after your move**. So you
cannot know which letters a move will bring when you choose it, the other
player never learns your letters, and neither can choose them. New letters are
known when the reply arrives.

At the end both reveal their seeds. Each side checks the seed against the
anchor, draws all letters again and checks every word played.

### Limits of this design

- **No doubling cube** in Backgammon (the gammon is only shown, it does not score): a player knows the dice of the turn
  before deciding to double. It would need an extra message each way.
- **Hidden letters are checked only at the end.** A modified app can play a
  letter it does not have; it is found when the seeds are revealed. A player
  who will not reveal leaves the result unconfirmed.
- Withholding a message cannot be forced: there is no clock.
- A player knows, and cannot change, what only they are meant to know. Nothing
  stops them from telling somebody.
