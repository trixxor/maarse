# Games graphic overhaul, batch A (branch games-look, from ab512af)

## Done
- Web client (maarse-client/index.html, section <games>): shared full-screen shell for ALL games (top bar: close, name, "with X", info, More menu; versus card with avatars, score and a coloured turn chip), calm tokens, light + dark, reduced-motion respected. Game picker with icons, game strip in the chat with icon + status chip.
- Tilewords: premium squares in green (letters) and slate (words), tiles with depth, last-move ring, placed-unsent tiles dashed + lifted, rack + preview + buttons right under the board, Shuffle, drag and drop (pointer events, mouse + touch, lifted tile above a finger, snap + lit square, works zoomed), tap-tile-then-square still works. Pure helpers: gmCellAt, gmSlotAt, gmArrange, gmReorder.
- Four in a row: shell, drop animation, tap-the-column arrows, depth discs (mine = green, theirs = ink). Rock-paper-scissors: shell, drawn icons, big choice cards.
- Accessibility (web): aria-labels on every Tilewords square and tile, Four in a row cells and columns, chess squares (with piece), backgammon points (with counts).
- Browser test: tools/games_browser_test.mjs passes (Give up via the More menu; new drag step: rack->square, square->square, square->rack, reorder).

## Left (Android part: see below once done)

## Rerun
    cargo build -p maarse-host
    node tools/games_browser_test.mjs target/debug/maarse-host.exe C:/Users/Dennis/AppData/Local/Temp/claude/s/104037316277/scratchpad/look
    cd android; ./gradlew --offline :app:testDebugUnitTest :app:assembleDebug

## Batch B must do
- Chess and backgammon: restyle boards (own-drawn vector pieces, checkers with depth, dice), drag of pieces; they already sit in the new shell (their `.gm-bottom` rows and boards are unchanged).
