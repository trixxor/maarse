# Games batch: chess and backgammon (host + PC web client)

## Done
- Host rules (committed): maarse-hostrules/src/games/chess.rs, backgammon.rs (+ tests dirs), mod.rs
  registration (codes 3 chess, 4 backgammon), new op "preview" (board with unsent parts of a move),
  `Rules::preview`. 104 hostrules tests pass; deep_perft (ignored, 90 s) passes.
- Chess: full legality, castling, en passant, promotion, mate, stalemate, draw by 50 moves, threefold,
  dead material, draw by offer ("=" suffix on a move) and accept ("draw").
- Backgammon: fair dice from both hash chains (fair.rs), bar, bearing off, must use both dice / larger die,
  doubles, no cube; gammon flag only shown. Cheating tests in games/tests.rs.
- PC web client: boards in maarse-client/index.html (GM_BOARDS.chess / .backgammon, gmUi, gmPreview).
- Browser test tools/games_browser_test.mjs extended: fool's mate in chess, 4 backgammon turns, give up.

## Rerun
    cargo test -p maarse-hostrules
    cargo build -p maarse-host
    node tools/games_browser_test.mjs target/debug/maarse-host.exe [screenshot folder]   (about 3-4 min)

## Left
- Not merged, pushed or released. Python tools/games_test.py was not extended (no chess/backgammon).
- docs/reference/games.md and docs/user/games.md do not yet describe chess/backgammon.
- i18n/da.json has no entries for the new strings (translation job).

## Android (done)
- GameModel.kt: `GameBoards` (tap logic, step joining, dice, last-turn text, chess end texts), `ChessTap`,
  `GameReply.preview`. Games.kt: `Games.preview` (set by the last `call`, only for op "preview").
- ui/GamesUi.kt: `ChessBoard`, `BackgammonBoard`, `PickUi` (sel/parts/pre/promo/draw, reset when the board
  changes), pieces drawn from the same paths as the web client. Wide dialog for these two games.
- Tests: GameModelTest (4 new tests); all 162 Android unit tests pass.
- Phone test (Galaxy A71, adb 192.168.20.124:5555): a host-made opponent (scratchpad seed.py / shuttle.py:
  host `/api/games` as a fake peer, store copied into files/games/<node>.json with run-as). Chess: select,
  marked squares, preview, Send move, accept-by-moving. Backgammon: Accept, opponent's roll text, dice, yellow
  rings, green targets, two steps, used dice grey, Send move. Screenshots in the scratchpad (chess1-5, bg1-7).
- Docs: docs/reference/games.md, docs/user/games.md.

## Android left
- Not exercised on the phone: promotion choice, draw offer/accept, bar entry, bearing off, "pass", end texts,
  gammon (covered only by the unit tests of the logic). Not tried with a real second device over the mesh.
- i18n: new strings (same as the web client) have no da entries yet (translation job).
- Test leftovers on the phone: two "my move" messages to the fake peer b9aa7e4b... in that chat (unsent, errored).

## Rerun (Android)
    cd android; ./gradlew --offline :app:testDebugUnitTest :app:assembleDebug   (needs android/local.properties)
    adb install -r app/build/outputs/apk/debug/app-debug.apk

# Word tile game (working name `words`, game code 5): host rules + PC web client

## Done
- Rules: maarse-hostrules/src/games/words.rs (+ words/tests.rs). 13 x 13 board with its own premium layout
  (QUARTER table), each player has their OWN 100-tile bag, tiles drawn with fair.rs (secret seed + a value of the
  other's chain that did not exist when the seed was fixed). Play, pass, swap (bag >= 7), blanks, 7-tile bonus 40,
  game ends when a player is out with an empty bag or after 6 scoreless turns in a row.
- Honesty: mid-game the host checks board, words, score and tile counts per bag. Ownership of tiles is checked at the
  end: the ending move carries the mover's seed, the other side answers with an automatic "reveal"; both replay the
  other's draws (anchor must match, every played/swapped tile must have been in the rack). A failing move is ignored.
- Letters and values are data: maarse-hostrules/data/words/letters.json (test, da, en). Word lists load from files:
  `games::set_word_list(lang, text)`; maarse-host reads `<data>/words/<lang>.txt` (re-read when a file changes).
  Only data/words/test-words.txt (tiny) is bundled. List fingerprint travels in the challenge; a different list
  blocks the accept. Licence research: docs/maybe/word-game-word-list.md.
- Catalog entry has `choices` (languages with a list); the challenge choice is the language key.
- Choice texts: `r.c.L,r.c.L*` (blank `*`), `swap:ABC` (`?` blank), `pass`, `accept`, `reveal` (automatic).
  `preview` returns the board with the pending tiles, `valid`, `problem`, `points`, `words`.
- Web client: GM_BOARDS.words in maarse-client/index.html (+ .gm-words CSS), language buttons in gmPick.
  tools/games_browser_test.mjs: word play, pass, swap, give up.

## Rerun
    cargo test -p maarse-hostrules
    cargo build -p maarse-host
    node tools/games_browser_test.mjs target/debug/maarse-host.exe [screenshot folder]

## Left
- No real Danish/English list bundled (licence decision is the user's). Name is a working name.
- docs/reference/games.md and docs/user/games.md do not describe this game yet; i18n/da.json has no entries.
- Not tried over a real mesh, not in Python tools/games_test.py.
- Giving up is the only way out of a stuck game (a failed reveal is ignored).

## Android to-do (next batch)
- GameModel.kt / Games.kt: nothing in the rules (JNI uses games::handle); the Android app must load word lists
  into `maarse_hostrules::games::set_word_list` (assets or files dir, e.g. files/words/da.txt) before calls.
- ui/GamesUi.kt: `WordsBoard` like the web client: 13 x 13 grid with premium colours (premium string, cells,
  values), rack of tiles, tap tile then square (parts `r.c.L`), blank letter picker, Undo/Clear, preview op for
  score/problem, Send move, Swap tiles (tap tiles, `swap:ABC`), Pass (confirm), Accept, last-move text, end counting
  text; wide dialog like chess; language choice buttons from catalog `choices` in the challenge dialog.
- GameModelTest cases for the tap logic; test on the phone with the host as a fake peer (see chess/backgammon notes).

## Tilewords on Android (done, branch worktree-agent-a04127ffcad9adb06)
- Display name is now "Tilewords" (maarse-hostrules/src/games/mod.rs KINDS, shared by web and Android); key `words`, code 5.
- Games.kt loads files/words/<lang>.txt via JNI `Games.nativeWordList` (maarse-android/src/lib.rs -> maarse_host::set_word_list), re-read when a file changes. No list bundled.
- GameModel.kt: GameKind.choices, GameBoards.words* (rack/parts/swap/hint logic). GamesUi.kt: WordsBoard, WordsUi, language buttons in GamePicker, wide dialog.
- Tests: GameModelTest 4 new cases; cargo test -p maarse-hostrules 119 passed.
- Phone (Galaxy A71, host as fake peer b9aa7e4b..., test word list): invitation, Accept, opponent swap text, rack, preview (middle-square problem, then HEN 12 points), Send move, last-move text. Screenshots in the scratchpad: words1-7.png.
- Not exercised on phone: blank letter picker, Swap, Pass confirm, end texts. Left on the phone: 'Tilewords: my move' messages (errored) in the b9aa chat; the seeded game file was removed.
- Left: real word lists (separate files), i18n entries.

## Tilewords word lists shipped (branch worktree-agent-a04127ffcad9adb06)
- Data + licences: third-party/wordlists/ (words/da.txt.gz, en.txt.gz, licenses/, LICENSES.md, README.md, expand.py, letters.json). gzip -9 -n, mtime 0.
- Host: maarse-host/src/games.rs embeds both gz (include_bytes), gunzips with miniz_oxide; `load_word_lists` uses the shipped list when `<data>/words/<lang>.txt` is missing; a user file wins; removing it brings the shipped one back. Same for maarse-server (same code). Installer/Debian script need no change.
- Android: gradle `copyWordLists` (Sync) puts the gz in assets/words/<lang>.words (renamed so AGP does not unpack it) + assets/licenses. Games.kt loads files/words/<lang>.txt if present else the asset through JNI `Games.nativeWordListGz` -> `maarse_host::set_word_list_gz` (same gunzip as the host). No unpacking to files/ is needed.
- Fingerprint: `games::word_list_fingerprint(lang)`; host test `host_and_app_paths_give_the_same_fingerprint`; `shipped_lists_are_the_licensed_files` checks SHA-256 and counts.
- Licence line under the language buttons in the game picker (web client + Android); there is no general licence screen on Android.
- Docs: docs/reference/games.md, docs/user/games.md updated.
- First games request on the host parses ~550k words (builds both lists once).
- Tests (2026-12-11): hostrules 119 passed; maarse-host 359 passed, 5 ignored; Android 166 unit tests, 0 failures, assembleDebug ok (APK 97.96 MB debug, assets +1.28 MB gz +0.04 MB licences); games_browser_test all passed (first run failed once: random rack had no word from the test's 40-word list, second run passed - pre-existing flake). Release host exe 14.75 MB (about +1.28 MB from the embedded gz).

## Real phone vs PC games (2026-12-11)

Galaxy A71 (debug APK of this branch) against a separate PC test host built from this branch (own data folder, web port 18080, `--public` so both sides joined nj01, nothing faked). A plain chat message arrived both ways first (PC to phone, "Delivered"; phone to PC, "Delivered").

| Game | Started from | Result | Move delay |
|---|---|---|---|
| Four in a row | PC | pass, phone won with four in column 4, PC saw "lost" | 1 to 4 s |
| Rock-paper-scissors | PC | pass, best of five finished 0:3, round list correct | 1 to 8 s |
| Chess | phone | pass: 4 moves each side, a capture (exd4, Qxd4), PC offered a draw with its move, phone tapped "Accept draw", both showed "A draw" | under 1 s to 6 s |
| Backgammon | PC | pass: accept, 3 PC turns and 2 phone turns, then the phone gave up, PC showed "won" | 1 to 7 s |
| Tilewords, Danish | PC | pass: PC played BINDE (20), phone played HELT through the E (10 points, preview correct), PC passed, phone swapped 2 tiles, then PC gave up | 1 to 6 s |

Findings:
- Games must be started toward the person (account) address. The phone is the master device of account 886d...; its messages and game moves come from the account address, not from the device address ed21... A game offered to the device address was received and shown on the phone, but the phone's answer arrived under the account address, so the PC game stayed "offered" for ever. Offering the same game to the account address worked at once. Not fixed: the host does not map a device address to its account for games. A person adding a contact by the node address of a linked phone will hit this.
- The PC web client showed the phone only as "Unnamed 886d" in the Tilewords header while the phone shows its own name "hjujuu".
- On the phone, Chess, Backgammon and Tilewords are full screen and edge to edge; tiles and rack (about 140 px wide) are easy to hit. Four in a row and Rock-paper-scissors stay in a dialog (board about 710 px of 1080 wide).
- Phone backgammon points have no content description for rings (yellow) or targets (green); only a screenshot shows which points can be tapped.
- No app crashes in `adb logcat` (no FATAL EXCEPTION).
- Screenshots: scratchpad `real-*.png` (four-invited, four-won, chess-black, chess-draw-offer, backgammon-invited, backgammon-turn, backgammon-myturn, words-invited, words-myturn, words-preview, words-swap).

### Real-phone fixes (2026-12-11)
- Item 1 done: games now follow a person across linked devices. `Request.same` (hostrules games) lists other addresses of the sender's person; a game made with one of them moves to the sender's address on "receive". maarse-host `games::call` fills `same` from a registry that the node fills in `person_peer` (device to person). Same Rust on PC, server and Android (JNI). Unit tests both directions + a stranger cannot take over. Limit: the link is learned when the node has seen a message from the device (cert checked); with no link known the game stays "offered" (no hint added).
- Item 2 done: announce field 0x08 carries the person address; web `announcedName` and Android `Node.label` fall back to the name of a device that claims that person ("~hjujuu" instead of "Unnamed - 886d"). Claim is unverified, so it keeps the "~" mark.
- Items 3-5 (accessibility, full-screen Four/RPS, Tilewords gap) skipped by order: a separate games graphics overhaul covers them.
