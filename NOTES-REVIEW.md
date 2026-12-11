# Games design review, batch 1 (branch games-review, from main 6c64d57)

Brief: docs/maybe/games-design-review-2026-12-11.md (items 1-13). Android and web client done together.

## Done (Android + web)
1. Top bar: back arrow + game name only (no "with ..."). Android: bar like SubPage; web: arrow button in the game dialog bar.
2. Names: friendlyName(Node.label) on Android everywhere in games (status, versus card, picker, texts); web label() already gives "Unnamed · b9aa".
3. Avatars: the app's Avatar on Android (me = my name/address); web uses the chat list's `.av` (letter, "?" for unnamed).
4. Palette: letter premiums are neutral grey-greens (3L strong, 2L soft), words stay green. Same values in GameTokens and --gm-* tokens.
5. Buttons: Material defaults (filled primary, outlined others). Tilewords: nothing placed = Swap, Pass, Shuffle; tiles placed = Undo, Clear, Send move (only primary); swap mode = Cancel, Swap n. Shuffle moved from the hint row into the action row.
6. How to play is a sheet (EditSheet / editDialog), not an inline box. More menu: Take it back, Send again, Give up (last).
7. Picker is a sheet with one row per game (icon, name, description, chevron). Rock, paper, scissors and Tilewords open a second step (RPS cards; Tilewords Danish | English control + Challenge).
8. "Test" word list hidden unless no real list exists (pickableLanguages on Android; same filter on web).
9. Licence: one line "Word lists: Stavekontrolden and SCOWL" opens the licence text.
10. Rules text now says "Drag or tap" for chess and backgammon (maarse-hostrules/src/games/mod.rs, text only).
11. Icons: one 24x24 line set (stroke 1.8): pawn, four circles, dice for backgammon, rock as a stone, scissors, A tile. Same paths on both sides.
12. Chat strip is one line ("Games: Four in a row · your turn, +4", my turn first) that opens a list sheet/dialog; red warning when the last move could not be sent.
13. Game messages are one small centred line ("You played in Tilewords", red "· not sent" on failure), tap opens the game. GameText.event (Android, unit tested) and gmEventLine (web).
New Danish strings are in i18n/da.json.

## Left for batch 2 / found on the way
- Item 22 (theme change closes the open game) seen again: switching dark/light returned to the chat list.
- Chat list preview still shows "Tilewords: my move" (a message line, not a bubble); could use the same event wording.
- Web strip/dialog opens games in a centred dialog on wide screens (kept; the back arrow matches the phone).
- Chess end screen: the hint line "You play white." remains under the versus card (batch 2, D).
- Documentation: no docs describe the old strip/picker; not changed.

## How to rerun
    cd android; ./gradlew --offline :app:testDebugUnitTest :app:assembleDebug
    cargo build -p maarse-host
    node tools/games_browser_test.mjs target/debug/maarse-host.exe <shots dir>      (dark, 390 px)
    GAMES_LIGHT=1 node tools/games_browser_test.mjs ...                              (light)
    GAMES_WIDE=1 node tools/games_browser_test.mjs ...                               (1280 x 800)
    python tools/i18n_check.py; node tools/client_syntax_test.mjs; node tools/phone_parity_test.mjs
