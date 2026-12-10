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

## Android to-do (next agent)
Files: android/app/src/main/java/dk/maarse/app/Games.kt, GameModel.kt, ui/GamesUi.kt (see FourBoard/RpsBoard,
the `when (g.game)` near line 205). Copy the web client logic exactly:
1. Catalog already comes from the host; add "chess" and "backgammon" branches that draw boards.
2. New request op "preview" (peer, id, choice) -> response.preview is the board JSON; keep unsent parts
   (ui state: sel, parts, pre, promo, draw) reset whenever the game board changes.
3. Chess view JSON: cells (64 chars, our side at bottom, uppercase white), moves [[from,to,"e2e4"]], last,
   check, white, offer, offered, end. Tap piece -> tap marked square; several moves to one square = promotion
   choice (q r b n); preview with the move text, "Send move" sends it (suffix "=" offers a draw), "Undo",
   "Accept draw" sends "draw". Piece shapes: same paths as GM_PIECES (already in GamesUi.kt as per web comment).
   End texts: GM_CHESS_END. Invited chess: moving accepts.
4. Backgammon view JSON: points[24] (+ours, -theirs, point 1 = our home), bar[mine,theirs], off[mine,theirs],
   accept, dice, left, steps [[from,die,to]], done, last, gammon. Tap checker (point with a step from it, 25 = bar),
   tap target (to 0 = take off; keep the larger die when two reach the same place), preview with "from.die,..."
   joined by commas; "Send move" sends the joined steps, or "pass" when nothing can move; "Accept" sends "accept".
   Layout: top 13-24, bottom 12-1, bar between halves.
5. Test on the phone (adb 192.168.20.124:5555) against a host, and keep wording identical to the web client.
