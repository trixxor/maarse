# fw-trial click-through on phone (Bluetooth) and PC web client - 2026-12-09

## Setup
- Heltec V4 (COM6) flashed with the throwaway test key, 0.9.18; signed 0.9.19 and 0.9.20 built (same commands as fw-trial-e2e-notes.md).
- The Heltec was a Wi-Fi backbone node (Wi-Fi enabled, peer nj01). Bluetooth is off in Wi-Fi mode, so Wi-Fi was switched off over USB for the test (SetWifi with an empty password keeps the saved one) and is switched on again at the end.
- Phone: Galaxy A71, app 0.5.0 (built from this branch), mode "This phone is the node", radio before the test: "Maarse-node - over USB" (stored name, not connected). App language English, system language Danish, dark mode, font scale 1.1 (all left unchanged).
- The Heltec has its own Bluetooth code (not the factory one); the older lab code worked. Pairing on Samsung needs two system dialogs (confirm, then the code).

## Step 1 connection
- After the first pairing the Firmware page showed "Waiting for an answer. A radio with older firmware never answers..." (state 255) for about 3 minutes, although the radio was fine and new. Only Disconnect + Connect in "How this phone connects" fixed it (the Bluetooth link made before the bond was not usable). The text is misleading for a Bluetooth radio that has not answered yet.
- Then: "heltec-v4 - Bluetooth", "Running 0.9.18 - up to date".

## Step 2 phone: Use my own build, update 0.9.18 -> 0.9.19 (Bluetooth)
- File picker (Samsung "My Files", multi select of fw0919.manifest + fw0919.bin from /sdcard/Download): OK. Page says "Image saved.", "Your own files: heltec-v4 0.9.19", button "Update to 0.9.19 (my file)". Confirm dialog text fits.
- Push: started 22:15:33, "Sending 0 %" 22:15:36, 100 % and "Restarting the radio" 22:34:18 -> about 1040 s for 1326128 bytes = about 1.25 KB/s over Bluetooth (about 17 min). The progress bar and "Sending (N %)" move about 1 % per 10.5 s the whole time.
- After the restart: "Testing the new firmware (100 %)" at 22:34:32 (job line), and 11 s later "The new firmware works and is kept. (100 %)" (auto keep by the host). The device card went straight to "Running 0.9.19 - up to date"; the trial card (min left, Keep this version, Go back) was not caught in the 1.5 s refresh, the host keeps within about 10 s.
- Text is not cut off at font scale 1.1 in dark mode.
- UI wart: the radio is called "modem 127.0.0.1:47081" (the link name of the phone's internal Bluetooth bridge) in the card subtitle, the confirm dialog title ("Update modem 127.0.0.1:47081?"), the job card title and the message "Updating modem 127.0.0.1:47081 to 0.9.19." Not a name a person understands.

## Step 3 phone: 0.9.19 -> 0.9.20, Go back during the trial (attempt 1)
- Push 22:35:44 -> "Restarting the radio" 22:54:13 = 1110 s (about 1.2 KB/s). Same speed as before.
- The trial card was caught (a script dumps the screen about every second): "Testing the new firmware – 15 min left", buttons "Keep this version" and "Go back" (Go back is the outlined button under it; both full width, 48 dp high, nothing cut off). It was on screen for only about 3 s: first seen 22:54:27, gone at 22:54:30.
- The script tapped Go back at 22:54:27 (one second after the screen dump that showed it). Result: radio stayed on 0.9.20 and the job ended "The new firmware works and is kept." The race was lost (the host keeps after the radio has answered twice; a phone person has about 3 s) or the tap missed. Attempt 2 below taps blindly on the button position from the moment the radio restarts.

## Step 4 phone: 0.9.20 -> 0.9.21, Go back (attempt 2, blind taps on the Go back position from "Restarting the radio" on)
- Push 22:56:05 -> 23:14:30 = 1105 s. Trial card seen 23:14:43 ("Testing the new firmware – 15 min left", Keep this version, Go back).
- Result PASS: radio went back to 0.9.20. Job card ends "Went back to the previous firmware, as you asked. (100 %)"; the device card shows "Running 0.9.20" and, in red, "The new firmware did not start properly, so the radio went back to the previous version." plus the "Update to 0.9.21 (my file)" button again.
- Bug (wording): after a Go back that the person asked for, the red text says the new firmware "did not start properly". The radio only reports ROLLED_BACK, it cannot tell a requested go back from a crash. Android FirmwareScreen.kt (the `rolled_back` Text under the card), web client index.html fwDeviceRow (`d.rolled_back`) and server.html (about line 1358) all say this. Suggested: neutral text ("The radio is back on the previous version.") or let the host remember that the person asked.
- Message "That device is not connected any more." under the job card: my script kept tapping Go back after the radio had gone (the link id changed after the restart); harmless, not a bug.
- The job text "(100 %)" wraps as "(100" / "%)" on a 1080 px wide screen at font scale 1.1 (cosmetic).
- Phone summary: BLE push is slow (1.2 KB/s, about 18 min for the 1.3 MB Heltec image); the trial card can only be used for about 3 s because the host keeps the new firmware by itself once the radio answered twice.

## Step 5 PC web client (headless Edge through the dev host on 18080, Danish UI because the fresh profile is Danish)
- Heltec on USB (phone Bluetooth disconnected). Update 0.9.20 -> 0.9.21, automatic keep: push about 20 s, restart, "Tester den nye firmware – 15 min. tilbage" with "Behold denne version" / "Gå tilbage" visible about 3 s, then "Kører 0.9.21 · opdateret" and the job line "Den nye firmware virker og beholdes. (100 %)". PASS.
- 0.9.22 kept the same way, then 0.9.23 with Go back clicked 0.1 s after the trial card appeared: job "Going back to the previous firmware." then "Went back to the previous firmware, as you asked. (100 %)"; device "Kører 0.9.22" with the red/warn text "Den nye firmware startede ikke ordentligt, så radioen gik tilbage til den forrige version." (same wording issue as on the phone). PASS.
- During the restart the panel shows for about 3 s "Ingen radio er forbundet" and then "Venter på svar. En radio med ældre firmware svarer aldrig..." (state 255), then the trial card. Misleading for a moment, cosmetic.
- Danish gaps: job texts from the host stay English ("Starting", "Sending", "Restarting the radio", "Testing the new firmware", "Updating serial COM6 to ...", "Went back to the previous firmware, as you asked."), the page header "Firmware update" and "nothing found yet · checked not yet". The trial line, buttons and "The new firmware works and is kept." are translated.
- server.html Firmware section: not served by the dev host (404), code read only (same texts as index.html).

## Fix made (UI only, both sides)
- The phone showed the radio as "modem 127.0.0.1:47081". Android FirmwareScreen.kt: `radioName()` shows "<board> (Bluetooth)" for names starting "modem " in the confirm dialog title and the job card, and hides that line under the card; web client index.html `fwRadioName()` does the same (parity). Android APK rebuilt (dist/maarse.apk) and installed; not seen on screen afterwards because the Heltec is back in Wi-Fi mode (no Bluetooth). Host message "Updating modem 127.0.0.1:47081 to ..." is still produced by the host (fwupdate.rs, job name taken from the link name); not changed.

## End state
- Heltec COM6: real release key build (pubkey b48635bf...3203), version 0.9.18, answers IDLE 0.9.18 (checked through the dev host). Wi-Fi switched on again (Private, peer nj01), joining.
- Dev host stopped. Service "Maarse" untouched.
- Phone: still "This phone is the node", Phone node online, font scale 1.1, dark mode, language English as before. The radio entry now points to Maarse-b002 (Heltec) over Bluetooth instead of the earlier stored USB "Maarse-node" (its address usb:VID:PID was not recoverable); the Bluetooth bond with Maarse-b002 was removed again.

## Bluetooth speed after 055d266, and the resend fix - 2026-12-09/10
Heltec V4 with the test key, Galaxy A71, phone node, app built from this branch. Android grants the high priority request: connection interval 15 ms (value 12), latency 0, MTU 247.

Host change (maarse-host/src/fwupdate.rs, no firmware or protocol change): the first "wrong offset" answer at the acknowledged offset now rewinds and resends at once (once per offset; the 4 s silence rule stays as fallback). Before, every lost chunk cost at least 4 s. New test `a_lost_chunk_is_resent_without_waiting_for_the_silence_rule`; `cargo test -p maarse-host fwupdate` 10 pass. The host logs one `[fw]` line per push (time, resends, stalls, pauses).

| Run | Image | Send time | Speed | Resends | Stalls | Longest pause |
|---|---|---|---|---|---|---|
| before 055d266 | 1326128 B | about 1050 s | 1.2 KB/s | - | - | - |
| 0.9.18 -> 0.9.21 | 1326128 B | 59 s | 22 KB/s | 1 | 0 | not logged |
| 0.9.21 -> 0.9.22 | 1326128 B | 61 s | 21 KB/s | 0 | 0 | 78 ms |
| 0.9.22 -> 0.9.23 | 1326128 B | 61 s | 21 KB/s | 0 | 0 | 71 ms |

- All three images passed the SHA-256 check, installed and were kept. Loss: 1 resend in about 16500 chunks. No pauses over 300 ms in the two runs that logged them (flash erase, window and connection interval cause none worth fixing). Because loss is rare, no pacing and no write-with-response run was done.
- Remaining risk: the radio's TrouBLE host drops a write silently when its GATT queue (8) is full, and the length-prefixed framing cannot tell which bytes went missing. A drop inside a frame could put wrong bytes in flash; the final SHA-256 check refuses such an image and the transfer must be repeated. Not seen.
- Ordinary use over the same link: four channel messages (the longest about 150 characters) to a test channel all showed "Sent"; the radio's airtime counters rose. Receiving LoRa messages over this link was not tested.
- Screen: confirm dialog "Update heltec-v4 (Bluetooth)?" and job card "heltec-v4 (Bluetooth) -> 0.9.xx" are right. The card still shows the host's line "Updating modem 127.0.0.1:47081 to ..." (not changed).
- Still there: after a new connection the Firmware page shows "Waiting for an answer" for about 10 s, because the host's first OtaStatus is sent before the Bluetooth link is open.
- Pairing: two of three scripted attempts failed (SMP status 11) before one with the same code worked; cause not found.
- Left on the phone: the test channel #blelab7x (history deleted; there is no way to leave a channel in the app). It shows as "##blelab7x" in the list.
- End state: Heltec COM6 on the release key build 0.9.18, IDLE, Wi-Fi linked to nj01; Bluetooth bond removed; phone in "This phone is the node". The phone keeps the app with the host change; the PC service was not rebuilt.
