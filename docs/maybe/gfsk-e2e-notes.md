# Fast update over GFSK: end-to-end notes (2026-12-10)

## Transmit power

- `dbm` -128 (`fastota::DBM_OWN`) = "the radio's own configured LoRa tx power"; the host's default
  (`POST /api/firmware/fast` without `"dbm"`). An explicit value (-9 to 22) still overrides. Resolved in the
  firmware (`FastOtaStart` and `FastOtaSend`). Spec section on the fast update updated.
- Legal limit on 869.525 MHz: 500 mW ERP = 27 dBm ERP. Configured values read from the boards: XIAO nRF52840 and
  WisMesh Tag 22 dBm, Heltec V4 10 dBm (into the PA).
  - SX1262 boards without a PA: at most 22 dBm conducted; assumed antenna gain up to 2 dBi (0 dBd): about 22 dBm ERP.
  - Heltec V4 at 10: about 17-21 dBm out of the PA (figure from `firmware/esp/src/main.rs`, not measured); assumed
    antenna up to 3 dBi: at most about 22 dBm ERP.
  - Not covered: a Heltec V4 owner who raises the setting to 22 (PA about 27-28 dBm by the data sheet) with a
    gain antenna can exceed the limit, for LoRa as well as for GFSK. Nothing in the firmware stops that.

## Bugs found and fixed

1. A host received nothing over its USB or Bluetooth radio. The host sends `GetName` to the modem every 10 s
   (since fd8b0a5, 2026-12-05, also on main) and the firmware left modem mode on it; the repeated `0x41` every
   20 s was followed at once by the next `GetName`. Traffic log: 0 received packets in 5 minutes. Fixed in
   `firmware/common/src/node.rs` (`GetName` answered without leaving modem mode).
2. Web, Firmware > Advanced: the "Use my own file" check box was stretched across the row. CSS fixed (the Android
   screen has its own layout).
3. "Which repeater?" was empty on a host that had not heard an announce (repeaters announce every 12 h, so
   "wait a minute" did not help). Web and Android now also scan for repeaters in radio reach when the step opens
   and list the answers (same wording). Seen on the web; Android only compiled.
4. After the repeater restarted into the new firmware it could not read the administrator's commands: the
   encryption session was gone and so was the host's key, and `resync` gave up silently when the key was unknown.
   The host stayed on "Almost done. Restarting…" and a Heltec on trial could not be confirmed. Fixed in the
   firmware: `resync` asks for the key, and a node keeps an administrator's key in flash (`pin`) when it accepts a
   command from it.

## Run H1: XIAO (COM7, dev host) -> Heltec (COM6), firmware before fix 4

Screens h1-*.png. Check 8 s. Transfer: ready after 6.5 s, 1,364,692 bytes, 5769 frames, 110 again (1.9 %),
144.9 s, one attempt. Then stuck at "Restarting the radio" (bug 4): the Heltec ran 0.9.19 on trial and answered
nothing.
Result screen after 1125 s: "We could not confirm the update / Wait a few minutes, then try again to check."
5. Web and Android: the check asked the repeater once and gave up after 30 s. A repeater that has just restarted
   needs two questions to set up encryption again before the third is answered, so a person had to press "Try again"
   twice (seen in run H2). Both clients now repeat the question every 11 s for 45 s.

## A flapping Bluetooth link eats everybody's airtime (seen here; fixed after 0.9.22)

The test phone's app reconnected to an out-of-reach Bluetooth radio every 8 s (status 133) and its node announced on
each link-up. Those announces (address ed212624) were relayed over LoRa: about 217 distinct ones within a few runs,
about 1.2 s of airtime each at SF9. The dev host's radio (a host is always a repeater) reached 98.5 % of its hourly
duty-cycle budget and the update was refused ("Your radio has sent as much as it may this hour"). The app was
force-stopped for the tests (about 09:30) and started again afterwards.

Fixed afterwards in the host (`maarse-host/src/node/radio_hello.rs`): unit tests, and a fake bridge that drops the
connection every 4 s (0.9.22: 12 announces in 12 connections; fixed: 2, the start-up announce and one when the radio
first answered). Not yet repeated with a phone and a radio.

**Relaying during an update, looked into and left as it is.** While a radio sends over GFSK it sends no LoRa at all,
so a sending host holding back its relaying during its own transfer would only move those packets from the queue.
What can hurt is airtime spent before the update (the same 10 % band and budget) and other nodes on 869.525 MHz that
cannot know an update is running. Options, none built: reserve part of the budget for updates (changes relaying in
normal operation); have the sending host stop relaying from the moment the update page is opened (helps little);
or an on-air "update running, hold back" message that neighbours obey (a protocol addition, and anyone could use it
to silence repeaters unless it is signed by an administrator).

## Remote XIAO radio setting

The remote XIAO (0c858e03) was configured to -9 dBm when the session began (probably left from lab tests). With "own
power" as default, such a radio sends GFSK at -9 dBm, where GFSK does not get 20 m although LoRa does. It was set to
22 dBm for the tests and restored afterwards.

## Run H2/H3 (Heltec, firmware with all fixes)

- H2: "Stop" pressed 1 s after "Start update" (during "Getting ready…"): "Nothing was changed, the repeater works as
  before / You stopped the update." (h2-stopstart-*.png).
- H3: "Try again" then "Start update": refused, airtime budget used up (see above).

## Runs R1/R2: XIAO (COM7) -> XIAO nRF52840 20 m away, over the mesh only (all fixes, own power = 22 dBm)

- R1 (r1-*.png): check 3 s; ready after 45.4 s (one run, cause of the long wait not looked at); "Stop" at 40 %
  (22 s of sending): "Nothing was changed… You stopped the update."
- R2 (r2-*.png): "Try again" a few seconds later. Check 15 s; ready 6.8 s; continued from the blocks already written:
  218,072 bytes, 912 frames, 7 again (0.8 %), 30.9 s. "The repeater is updated" 158 s after "Start update"
  (about 2 minutes of that is the restart and re-establishing encryption).
- Whole image estimate from the 40 % + 60 % parts: about 53 s of sending for 386 KB.

## 100 vs 200 kbps at 20 m (2026-12-10, second comparison)

WisMesh Tag (COM12) sends, XIAO nRF52840 20 m away in another room receives. 163,840 bytes (40 blocks, 680 frames
without repeats), no install, rates alternating, each run only after both radios answered as idle. The Tag sends
instead of the XIAO of the earlier runs because the XIAO's duty-cycle budget was used up by the update runs. Raw log:
`gfsk-data/rate-comparison-2026-12-10.log`. All 18 runs are listed; none failed or was skipped.

| time | kbps | dBm | round | finished | window s | blocks | frames | resent |
|---|---|---|---|---|---|---|---|---|
| 09:44:51 | 100 | 8 | 1 | yes | 18.0 | 40/40 | 684 | 4 |
| 09:45:33 | 200 | 8 | 1 | yes | 10.7 | 40/40 | 681 | 1 |
| 09:46:07 | 100 | 14 | 1 | yes | 17.8 | 40/40 | 680 | 0 |
| 09:46:49 | 200 | 14 | 1 | yes | 10.6 | 40/40 | 681 | 1 |
| 09:47:23 | 100 | 22 | 1 | yes | 17.8 | 40/40 | 680 | 0 |
| 09:48:04 | 200 | 22 | 1 | yes | 12.7 | 40/40 | 697 | 17 |
| 09:48:41 | 200 | 8 | 2 | yes | 10.8 | 40/40 | 683 | 3 |
| 09:49:15 | 100 | 8 | 2 | yes | 17.9 | 40/40 | 683 | 3 |
| 09:49:56 | 200 | 14 | 2 | yes | 10.7 | 40/40 | 683 | 3 |
| 09:50:31 | 100 | 14 | 2 | yes | 17.8 | 40/40 | 680 | 0 |
| 09:51:12 | 200 | 22 | 2 | yes | 10.6 | 40/40 | 680 | 0 |
| 09:51:55 | 100 | 22 | 2 | yes | 18.9 | 40/40 | 685 | 5 |
| 09:52:37 | 100 | 8 | 3 | yes | 18.0 | 40/40 | 686 | 6 |
| 09:53:19 | 200 | 8 | 3 | yes | 11.6 | 40/40 | 681 | 1 |
| 09:53:54 | 100 | 14 | 3 | yes | 17.8 | 40/40 | 680 | 0 |
| 09:54:35 | 200 | 14 | 3 | yes | 10.7 | 40/40 | 682 | 2 |
| 09:55:10 | 100 | 22 | 3 | yes | 17.8 | 40/40 | 680 | 0 |
| 09:55:51 | 200 | 22 | 3 | yes | 10.6 | 40/40 | 680 | 0 |

| kbps | dBm | mean window s | resent of frames |
|---|---|---|---|
| 100 | 8 | 18.0 | 13 of 2053 |
| 100 | 14 | 17.8 | 0 of 2040 |
| 100 | 22 | 18.2 | 5 of 2045 |
| 200 | 8 | 11.0 | 5 of 2045 |
| 200 | 14 | 10.7 | 6 of 2046 |
| 200 | 22 | 11.3 | 17 of 2057 |

Reading: on this day's link both rates are clean at all three powers (at most 2.5 % resent in a run), and 200 kbps
takes about 60 % of the time (10.9 s against 18.0 s). The numbers do not show where either rate stops working, and
the earlier day on the same spot had 23-43 % resent at 14 dBm and 200 kbps getting nowhere at 8 dBm. So they do not
justify a change: **100 kbps stays the default** (about 3 dB more margin).

6. Web and Android: when only the second reply (the board) was lost over the radio, the check said "This repeater
   cannot be updated this way / Update it once with a cable" after 10 s (run H4, first try,
   h4-bug-second-reply-lost.png). Both clients now repeat the question until both replies are there (45 s).

## Run H4: XIAO (COM7) -> Heltec, all fixes: success

h4-*.png. Check 13 s. Ready 2.2 s. 1,364,772 bytes, 5721 frames, 62 again (1.1 %), 143.5 s. "The repeater is
updated" 300 s after "Start update"; the new firmware was kept (trial confirmed over the mesh). The 155 s after the
transfer: about 75 s until the first reply (route search and the new encryption session; questions go every 18 s),
then status and confirm exchanges with lost or late replies. Not a failure, but it could be made much shorter.
Stop and "Try again" mid-transfer were run on the XIAO (R1/R2), not on the Heltec.

## End state (2026-12-10, about 11:25)

COM6, COM7, COM12 and the remote XIAO: this tree, release key b48635bf (a test-signed manifest is refused on the
Heltec and both XIAOs; not tried on the Tag), 0.9.18, IDLE, no administrators. Remote XIAO back at -9 dBm. Dev host,
headless browser and SSH bridge stopped; service "Maarse" untouched; phone app started again. Nothing committed.
Checks: `cargo test -p maarse-host fwupdate` 17 passed, `cargo test -p maarse-core --lib` 270 passed,
`firmware/common` 37 passed, `i18n_check` clean, Android Kotlin compiles (not run on the phone).
