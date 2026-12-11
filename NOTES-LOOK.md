# Games graphic overhaul, batch A (branch games-look, from ab512af)

## Done
- Web client (maarse-client/index.html, section <games>): shared full-screen shell for ALL games (top bar: close, name, "with X", info, More menu; versus card with avatars, score and a coloured turn chip), calm tokens, light + dark, reduced-motion respected. Game picker with icons, game strip in the chat with icon + status chip.
- Tilewords: premium squares in green (letters) and slate (words), tiles with depth, last-move ring, placed-unsent tiles dashed + lifted, rack + preview + buttons right under the board, Shuffle, drag and drop (pointer events, mouse + touch, lifted tile above a finger, snap + lit square, works zoomed), tap-tile-then-square still works. Pure helpers: gmCellAt, gmSlotAt, gmArrange, gmReorder.
- Four in a row: shell, drop animation, tap-the-column arrows, depth discs (mine = green, theirs = ink). Rock-paper-scissors: shell, drawn icons, big choice cards.
- Accessibility (web): aria-labels on every Tilewords square and tile, Four in a row cells and columns, chess squares (with piece), backgammon points (with counts).
- Browser test: tools/games_browser_test.mjs passes (Give up via the More menu; new drag step: rack->square, square->square, square->rack, reorder).

## Android (done)
- ui/GamesUi.kt: full-screen shell for ALL games (top bar close/name/with X/info/More, Versus card with avatars + score + TurnChip, info panel), GameIcon, GameStrip rows with chip, picker cards, Four in a row (depth discs, arrows over open columns, bouncing drop, reduced-motion aware), RPS (drawn hands, big cards), Tilewords (same tokens as web, tiles with depth, dashed placed tiles, rack under the board, Shuffle, drag and drop with a lifted tile 54 dp above the finger, snap + lit square, works zoomed via ZoomState).
- GameModel.kt pure helpers + tests (GameModelTest.dragAndDropHelpers): squareAt, slotAt, rackArrange, rackReorder, wordsMovePart. 167 Android unit tests, 0 failures.
- Semantics: content descriptions on Tilewords squares/tiles/rack, Four in a row columns and cells, board containers.
- New strings: i18n/pending-games-look.json (da.json untouched). The hint text changed on both sides to "Drag a tile onto the board, or tap a tile and then a square."

## Checked
- Web: tools/games_browser_test.mjs all passed (dark default and GAMES_LIGHT=1 light), including pointer-event drag steps.
- Phone (Galaxy A71, dark theme only: no in-app theme switch and display settings were left alone): strip, Four in a row, RPS, Tilewords, drag rack->square (mid-drag screenshot), square->square, square->rack, rack reorder by swipe.
- Not seen on Android: light theme (needs the system setting), a live drop animation (only the end state), blank-tile drop with the letter picker, zoomed drag on the phone (the maths is unit tested; web covers zoom drag only via the same rect logic, not tested zoomed).

## Left
- Chess/backgammon boards are not restyled (batch B). Their accessibility labels were improved on web (piece names, checker counts); Android chess/backgammon labels not touched.
- Android: the last-move line disappears while tiles are placed and the layout shifts by one line; web too.
- Swap mode: no drag (tiles are tapped).

## Rerun (phone seeding: scratchpad lookseed.py builds a store with Four in a row, RPS and Tilewords; back up files/games/<node>.json first and restore it)
    cargo build -p maarse-host
    node tools/games_browser_test.mjs target/debug/maarse-host.exe C:/Users/Dennis/AppData/Local/Temp/claude/s/104037316277/scratchpad/look
    cd android; ./gradlew --offline :app:testDebugUnitTest :app:assembleDebug

## Batch B (done)
- Chess and backgammon restyled on web and Android with the same tokens (--gm-* on web, GameTokens in GamesUi.kt): green/neutral board, own vector pieces (base, body, head per piece, gradient fill, edge, soft shadow; same path data on both sides, see GM_PARTS / PIECE_PARTS), checkers with depth (mine = accent, theirs = ink), dice with depth and a short tumble-in animation (skipped with reduced motion).
- Drag: web gmDragTile generalised (o.ghost, o.targets, o.cells, o.find, o.snap); chess uses gmCellAt, backgammon elementFromPoint. Android: PieceDrag + GameBoards.squareAt (chess) and new GameBoards.pointAt (backgammon, unit tested), lifted ghost 54 dp above the finger, legal targets lit, snaps. Pointer = element root position + change.position (accumulating `amount` drifted on the phone). Tap-to-move still works (checked on the phone and in the browser test).
- Polish A-g: premium hierarchy (3W strong green, 2W softer, 3L strong blue, 2L pale blue, readable in both themes), tile value small in the corner, plural wording (1 tile / 1 point) on both sides, new hint everywhere, symmetric versus card (avatar, name, score), Four in a row centred in the free height with a hint line (cells stay square so the board cannot grow beyond the width), light theme checked on the phone (cmd uimode night no, restored to yes).
- Browser test: chess drag and backgammon drag steps added; flake cause found: open1 took gm.games[0] but the host's order is not fixed, so "Accept" was sometimes waited for on the wrong game. Games are now opened by kind. Dark and GAMES_LIGHT=1 both pass.
- New strings in i18n/pending-games-look.json.
- Not done / ideas: left-over-tiles line has no singular; Android chess drag only tested for a pawn (promotion via drop shares the tap code); no animation of the opponent's piece moving.
