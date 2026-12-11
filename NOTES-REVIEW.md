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

# Batch 2 (items 14-23 and the batch 1 leftovers), same branch

## Done (Android + web)
14. Drag: two causes. (a) The lift was a fixed 54 dp (2 Tilewords squares). Now about one square: GameBoards.lift(cell, min, max) (Tilewords 32-56 dp, chess 36-56 dp, backgammon 40 dp); web gmLift() is the same rule. (b) Real bug: on Android the finger position was added up from drag amounts after being read as a position, so the slop-crossing movement counted twice and a quick drag threw the tile far ahead (measured on the phone: 3 rows above the finger; now 1.4 rows). Tilewords tiles now read change.position (GameBoards.fingerAxis for zoom). Unit tests: liftIsAboutOneSquare, fingerOnAZoomedSquare. Browser test uses gmLift instead of a fixed 54.
15. Backgammon: the points a tapped checker can reach are lit (`lit` also when `to`); web already did via .to, unchanged.
16. Backgammon outline boxes marked the last move: now the same tint as the other games (primary 17 %), no outline; How to play says so (rules text in maarse-hostrules/src/games/mod.rs).
17. Backgammon: the long line is gone from the screen (it is in How to play); one short hint stays.
18. Tilewords swap: "Choose tiles to swap" while nothing is chosen; Back leaves swap mode, the blank letter choice and the chess promotion choice before it leaves the game (GameFx.back on Android, gm.back + Escape on web).
19. Tilewords hint line is gone for good after the person's first tile on the board (Android SharedPreferences "maarse-games"/wordsHintSeen, web localStorage maarse.gmWordsHintSeen). The blank-letter text still shows.
20. RPS: rounds as a table (round, your hand, their hand, winner; winner's hand ringed), "Waiting for <name>" card with your hidden hand, "Send again" button under the hint (all games), fist icon for Rock (same paths on both sides).
21. Chess: white pieces get a darker, thicker edge (#2e3b35, 1.7 vs 1.15). "You play white." is gone; the versus card says "You · white" / "You · black".
22. Open game survives a restart (dark/light, rotation): MainActivity saves Nav (tab + stacks) in onSaveInstanceState (Nav.save/restore), ChatScreen game state is rememberSaveable. This also keeps open sub-pages (Settings pages, chats, contacts, sensors); the state inside such pages (typed text, scroll) is only kept where it was already saveable. A MeshCore chat (McNav.open) is not restored.
23. End screens reviewed on the phone (four won, RPS lost, chess mate, chess draw, backgammon won by give-up, Tilewords counted). Fixed: "Tiles left over" line is small like the other lines. Blank picker: the buttons row is hidden while a letter is chosen (it pushed the rack off the screen), keys 36 dp high, Back cancels.
Leftovers: the chat list preview says "You played in Tilewords" (gameEventLine, web gmEventText in lastLine). On wide web screens the game dialog has a close (X) at the right instead of the back arrow.
New Danish strings are in i18n/da.json.

## Rerun the phone seeding
Another agent installs its own APK on the same phone: check `dumpsys package dk.maarse.app | grep lastUpdateTime` and install -r again before measuring.
scratchpad: lookseed3.py (finished games for peers 1-7 = ...0abc0001..., blank-tile game peer 12) and lookseed2.py (active games, peer b9aa...). Open a chat with
`am start -n dk.maarse.app/.MainActivity --es conv dm:<address>` after force-stop (the conv extra needs the dm: prefix, else the app crashes in convTitle). Mid-drag screenshots: `input motionevent DOWN/MOVE/UP x y`.
Restore: push games-backup.json to /data/local/tmp, `run-as dk.maarse.app cp` into files/games/<node>.json, cmp against the backup (done, identical); rm shared_prefs/maarse-games.xml.
