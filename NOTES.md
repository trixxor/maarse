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
