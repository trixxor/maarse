# Repeater firmware update from the Android app: working notes (10 Dec 2026)

First test of the app's "Update a repeater" flow against real radios.
Baseline: main 798a1d5 (fast confirmation).

## Setup

- Phone: Android app, "This phone is the node", radio over Bluetooth as modem.
- Sender: Heltec V4 on USB power, released 0.9.21, linked to the phone by Bluetooth.
  It had the factory Bluetooth code, so it is the only radio whose code is known.
  A radio with the factory code cannot be a modem: a code must be chosen, and the
  protocol cannot go back to the factory code. The settings page is therefore read
  out first and written back afterwards.
- Target: XIAO nRF52840 on the PC (safe to flash by UF2, settings kept).
- WisMesh Tag: held by the PC service, not touched.

## Progress

### Found while connecting (before any update), fixed in ModemBridge.kt

1. Choosing another radio and pressing "Reconnect" kept the old radio link: `stop()`
   did not close the host's connection. Only Disconnect + Connect switched.
2. First pairing with a factory-code radio: the "Choose your own Bluetooth code"
   question never came (asked once, while the phone was still pairing). The Firmware
   page then said "Connect your own radio first" about a connected radio.
3. The app crashed right after "Save code" (RejectedExecutionException in
   ModemBridge). The code was saved.

Not changed: picking a radio takes effect only after "Reconnect"; the first pairing
via "Change" does not mention the factory code 123456 (Android's own window suggests
0000 or 1234).

### Run 1: app -> Heltec (Bluetooth) -> XIAO, Fast, own file: PASS

Check 23 s. Ready after 12.1 s, 381,044 bytes, 1584 frames (4 again), 34.9 s.
Report 39.5 s after the last data, kept 42.1 s. "The repeater is updated" 97 s after
"Start update". 0.9.22 -> 0.9.23 (test key).

Screen remarks: "Which repeater?" listed many repeaters "Not heard directly" with
only hex names, and "Continue" sat below all of them.

### Run 2 (app in Danish): Slower, Stop, "Prøv igen": PASS

0.9.23 -> 0.9.24. Stop after about 15 s of sending: "Intet er ændret, repeateren
virker som før / Du stoppede opdateringen." 6 s later. "Prøv igen": check about 30 s,
speed choice remembered, resumed (155,544 bytes left, 647 frames, 2 again, 25.5 s),
"Repeateren er opdateret" 76 s after the button (kept at 72 s).
Danish flow texts are good. English leftovers only under Advanced ("Image saved.",
the host's job texts).

### Run 3: XIAO on 0.9.20 (release key) -> released 0.9.21 from GitHub, Fast: PASS

The ordinary path: the app fetched the manifests and the image itself. The first
check said "Repeateren svarede ikke" although the repeater was on the desk: it had
just been restarted, the route search went unanswered for 53 s and the replies came
58 s after the check began (the check gave up at 45 s). "Prøv igen" worked.
1,573 frames (1 again), 35.5 s. "Repeateren er opdateret" 105 s after the button
(report 43 s, kept 52 s after the last data; the 0.9.21 image has no fast report).

### Changes made

- ModemBridge.kt: the three connection faults above. A link that stays deaf after
  pairing is made once more.
- Firmware check waits 90 s instead of 45 s (Android and web client).
- "Which repeater?" shows those heard directly; the rest behind "Show repeaters
  further away" (Android and web client).

Verified on the phone after the changes: pair a factory-code radio -> the code
question appears by itself (about 15 s) -> "Gem kode" -> no crash, radio connected;
"Forbind igen" really remakes the radio link. Web list checked in headless Edge.
The 90 s wait was not run against a freshly restarted repeater again.

### Not tested

Heltec V4, WisMesh Tag or XIAO ESP32-S3 as target from the app; a target 20 m away;
a USB-cabled sender on the phone; "My home computer" mode; lost report or rollback;
screen off or app in the background during an update.

## End state (10 Dec 2026, about 17:27)

Heltec V4: released 0.9.21 untouched, settings page byte-identical to before (factory
Bluetooth code again). XIAO nRF52840: released 0.9.21 UF2 by cable, client role, no
administrators, same identity and settings. Tag and lab XIAO not used. Phone: this
build of the app, same mode and chosen radio as before, language English, test files
and the pairing removed. Throwaway key and test images deleted.

## Leftovers done (10 Dec 2026, later)

- A radio chosen under "How this phone connects" is connected at once when that way is in use (a phone node
  also switches the modem on). A way not in use still waits for "Connect". Seen on the phone: choosing an
  unpaired radio brought up Android's pairing request with no further button.
- Before an unpaired Bluetooth radio is used, the app says that a new radio has the code 123456 (seen in
  English and Danish). The web client says it on "How this computer connects".
- Web client: "Radio on this computer" applies the chosen port at once (checked in headless Edge with a
  stand-in host, not against a real one).
- Firmware update texts from the host and the radio are in i18n/da.json ("Filen er gemt." seen on the phone).

Not tested: typing the code and the modem connection after pairing (cancelled at the pairing request), server
mode, "Through my radio only", a USB radio. `tools/setup_guide_browser_test.mjs` has 4 failures (map pin, and
role/name/place) both with and without these changes. "Your pages" still shows one English host text in Danish
("Not sharing: this node is a client...").

## WisMesh Tag as sender and as target (10 Dec 2026, evening)

App and host at 6b3c055. Targets ran current main with a throwaway key, radios on one desk, speed Fast,
own file. One run per row (two for the XIAO).

| Run | From | To | Check | Ready | Sending | Resent | Report / kept after last data | Button to result |
|---|---|---|---|---|---|---|---|---|
| 1 | app, Tag over Bluetooth | XIAO nRF52840 | 63 s | 10.2 s | 47.5 s, 381,044 B, 1583 frames | 3 | 40.2 / 50.7 s | 111 s |
| 2 | app, Tag over Bluetooth | Heltec V4 | 14 s | 5.9 s | 146.9 s, 1,355,004 B, 5624 frames | 5 | 11.3 / 13.9 s | 170 s |
| 3 | app, Tag over Bluetooth | XIAO nRF52840 | 17 s | 23.0 s | 47.3 s, 381,044 B, 1582 frames | 2 | 39.1 / 44.4 s | 118 s |
| 4 | web client, XIAO on USB | WisMesh Tag | 15 s | 11.6 s | 32.6 s, 391,552 B, 1635 frames | 11 | 39.2 / 43.3 s | 88 s |

All four ended with "The repeater is updated" and the new version running.

- With the Tag as the Bluetooth radio the XIAO takes 47 s to send; with the Heltec it took 35 s (run 1
  of the earlier test). Few frames were resent, so the radio link is not the reason. Cause not looked into.
- The Heltec as target from the app and the Tag as target had not been done before.
- Run 1's check was started some minutes after the XIAO had been restarted and took 63 s: the 90 s wait
  was needed (45 s would have said "did not answer").

Seen on the way, not changed:

- Just after the radio is connected, the Firmware page can say "Connect your own radio first" for some
  seconds.
- If the code is typed more than about 30 s after the pairing started, or is wrong, the pairing fails and
  Android asks again; the app says nothing about it. After one such round with a cancelled request the phone
  kept the link open without pairing (the radio was no longer found by a scan) until the radio restarted.

Not tested: the app with the XIAO nRF52840 as Bluetooth radio (its code was not known), XIAO ESP32-S3,
distance, Stop or rollback in these combinations.

Afterwards all three radios were on released 0.9.21 with the settings read before the test. The Tag keeps a
stored pairing for the phone; the phone's side of it was removed.
