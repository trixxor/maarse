# Setup guide v2: build notes (uncommitted)

Spec: `docs/mockups/setup-wizard-v2.html`. Surfaces: PC web client (`maarse-client/index.html`) and Android app.

## Done

1. Region lookup (shared)
   - Data: `maarse-client/regions-dk.json` (Natural Earth admin-1 1:10m, Denmark DK-81..DK-85, commit
     117488d, public domain, simplified 1.1 km, 16 KB). Built by `tools/make_regions_dk.py` (also refreshes the inline
     copy `// <regions-dk>` in index.html; `--check` verifies it). Android copies the JSON into assets (build.gradle.kts).
   - Algorithm (web `regionOfPlace`, Android `RegionLookup.kt`): point in polygon; else nearest border within 3 km;
     else nothing. Test: `node tools/regions_dk_test.mjs` (23 points incl. the seven from the brief).
   - Not DAGI: Dataforsyningen needs a token now (401); Natural Earth is the real open source used.
2. Web guide: `<setup-guide>` and `<first-start>` blocks in index.html. Browser test with a mock radio:
   `node tools/setup_guide_browser_test.mjs [screenshot folder]` (headless Edge, PC and phone width).

## Decisions
- Owner = site owner text (name, optional ", contact"), max 40 bytes. The firmware announces the owner only when the
  antenna height is set (site is_set), so the guide says so when the antenna step is skipped.
- Administrators: the person's linked devices, remembered in localStorage (`own-devices`) whenever the page was
  connected to its host; the radio's current administrators are kept as extra rows. No known devices: setAdmins is not
  sent (left as is).
- Radio-only / antenna-for-this-computer: no Wi-Fi settings sent, except that Wi-Fi is switched off (and the radio
  restarts) if it was on.
- Order of commands: role, name, sharing (telemetry flag kept), site, regions, admins, Bluetooth code, Wi-Fi last
  (the radio restarts right after it). Read-back: name, owner, antenna, place, regions, administrators, Bluetooth
  code ("own"), role, Wi-Fi; only answers that arrive after the read-back started count (`state.seen`).
- Name check: local node list only; text "No other radio with this name has been heard nearby." (not "free").
- Map (feedback round 2026-12-03): the place step now uses the existing Map tab component and tile source, so no new
  provider or dependency. Web: `mapLoadLibs`/`mapStyle` (MapLibre GL + PMTiles from `/map/`), one persistent
  `WZG.map` that is moved into each redrawn page; source = the host's map file if installed, else OpenFreeMap online
  (`MAP_ONLINE`, honours the Map tab's online switch). Android: `PlaceMap` in `SetupGuide.kt` on `rememberPhoneTiles`
  / `MapBackground` (file, else OpenFreeMap). Height of the map: PC `clamp(320px, 48vh, 520px)`, phone half the screen.
  + / - buttons 48 px, pinch/scroll zoom, max zoom 17 (web). Pin plus the 1 km disc for "Around here". Fallback: the
  outline of Denmark from the region data when libraries/tiles do not load within 15 s, no internet, or the online map
  is off; a hint says so. Privacy: OpenFreeMap sees the device address and the viewed area (said on screen); the pin
  and the region lookup stay on the device.
- Connection by role: repeater/relay: Wi-Fi (recommended), Radio only; own radio: Antenna for this computer/phone
  (recommended), Wi-Fi, Radio only; without Wi-Fi hardware only the options that do not need it. An untouched choice
  follows the role; a choice the role does not offer resets to the recommended one (web `wzNormLink`, Android
  `Guide.link`, shared table tested by `GuideLinksTest`). "Repeater next to the computer" stays under Advanced.
- Antenna height wording: "Height above the ground where the mast stands, in metres. Not above sea level..." (the
  core stores 0.1 m above ground); a second hint says what the gain is for.
- First start (web): shown once (`first-start-done`) when a connected node has no name. "Link to my other device"
  and "Follow another computer" leave the first start and open Account / Follow pages.

## Language (why the guide looked mixed in Danish)
The page and the app only read `i18n/da.json`. `i18n/pending-setup-guide.json` is not merged yet, so only texts that
already existed there ("Connection" = Forbindelse, "Continue" = Fortsæt, ...) were Danish and the new ones stayed
English. `tools/setup_guide_browser_test.mjs` merges the pending file in memory and checks every sentence, placeholder
and label of the guide and the first start against the merged Danish dictionary (and that the pending file does not
contradict `da.json`). After the real merge the Danish guide is complete. A web quirk found on the way: the pattern
entry `{0} of {1}` made English sentences with " of " come out half Danish, so the long sentences need their own
entries (they have them).

## Left / gaps
See the final report of the build; update here as batches finish.

## Status at the end of the build (2026-12-03)
- Web: radio guide (10 steps, 5 phases), first start, region suggestion, read-back: done; browser test passes (PC and phone width).
- Android: `ui/SetupGuide.kt` rewritten to the same steps; `RegionLookup.kt` (+ unit test, passes); first start extended
  (language on welcome, mockup wording for the use step, new `WelcomeRadio` step, account step then radio question);
  `gradlew assembleDebug` succeeds. Not run on a phone, not looked at on a screen.
- i18n: `i18n/pending-setup-guide.json` has Danish values for the new texts (web `{0}` and Android `%1$s` forms).
- Docs: `docs/guides/set-up-a-radio.md`, `docs/decisions/0014-signed-owner-link.md` (proposed).
- Android gaps: first-start choices have no "Recommended" tag (word is inside the text); "Yes, set it up now" switches the
  app to Bluetooth radio mode (the guide only works with the radio as node) and does not switch back; the street map is
  built but not looked at on a phone (touch handling inside the scrolling page, zoom buttons, pin position, credit line
  are untested); Wi-Fi network list works as before; administrators need the account to have been seen (OwnDevices pref).
- Web map tested in headless Edge with a plain stand-in style (no tile server, no internet needed); real OpenFreeMap tiles
  and the host's map file were not exercised in the test.
- Next: try on a real radio and phone; screenshots of the Android screens; decide about owner shown without antenna height.
