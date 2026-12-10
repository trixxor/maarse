# Firmware update test round 2 (10 Dec 2026, evening)

Real radios, released 0.9.22 (`4cdaddf`). Working notes, written as the tests run.

## Setup at the start

- Heltec V4 (USB, repeater role, 10 dBm), XIAO nRF52840 (USB, client role, 22 dBm), WisMesh Tag
  (USB, client role, 22 dBm). All 0.9.22, idle, two slots, no administrators. Settings read out
  before the tests and equal to the release-day snapshot.
- The installed PC host was **stopped** (tray "Stop", 19:50:55) when the round began. It was not
  started or touched.

## Tests

### 1. Repeater update from the PC web client, as a normal user: PASS

- The installed host was stopped, so the installed 0.9.22 host program was run as a second copy
  (own data folder, port 8090, no backbone) with the Heltec as radio. Target: XIAO nRF52840,
  repeater role, put on released 0.9.21 by cable first. Image: released 0.9.22 from GitHub.
- Firmware > Update a repeater > ~hans > Continue > Continue > Start update (Fast).
- Check 17 s, ready 9.9 s, 380,788 bytes in 32.0 s (2 frames again). "The repeater is updated"
  175 s after "Start update". Report 65.8 s and kept 130.6 s after the last data, 5 confirmations
  (a 0.9.21 image does not store the route, so this is the slow path).
- "Which repeater?" showed the two repeaters heard directly, with names.
- Note: in Simple mode "Firmware" is hidden in the settings menu (it belongs to Advanced).

### 4. Repeater restarted by cable, update started at once: PASS

(Run before 2 and 3.) Heltec V4 put on released 0.9.21 over USB (downgrade flag), XIAO on USB as the
host's radio. Web: check (the host now has a session with the Heltec), then the Heltec was restarted
by cable (RTS pulse) and "Start update" pressed 6 s later. The Heltec could not read the first start
command and asked for a new session; the update went on by itself. Ready after 75.0 s (limit 120 s),
1,354,956 bytes in 80.7 s (27 frames again), report 26.9 s and kept 38.8 s after the last data
(2 confirmations), "The repeater is updated" 195 s after "Start update".

Most of the 75 s are route searches towards the restarted node that stay unanswered (the first one
took 24 s). It works, with 45 s to spare.

### 6. Repeater 20 m away (lab XIAO nRF52840 in another room): PASS

(Run before 2 and 3.) Current firmware on both sides: lab XIAO flashed by cable with a build of
`4cdaddf` signed by a throwaway key (0.9.23), updated over the mesh to 0.9.26. Sender: Heltec V4
(10 dBm setting), host: release build of `4cdaddf` without a release key, own file, Fast.
The lab XIAO's power was 22 dBm for this run (its own setting is -9 dBm).

Check 8 s, ready 17.3 s, 381,044 bytes in 32.3 s (4 frames again), report 39.4 s and kept 41.8 s
after the last data (1 confirmation), "The repeater is updated" 93 s after "Start update".

### 2. Lost report and lost confirmations: PASS (ends "kept")

Injected in a temporary build of the new firmware (0.9.24, never committed): while on trial the
node throws away its report, the first two confirmations it receives, and its answer to the third.
XIAO nRF52840 on the desk, 0.9.23 -> 0.9.24, Heltec as the host's radio, own file, Fast.

Node log showed all four faults. The host asked, got "on trial" 60.7 s after the last data, sent
5 confirmations and had "kept" after 125.6 s; the web showed "The repeater is updated" (168 s
after "Start update", against 84 s for the same update without faults, run just before:
0.9.23 -> 0.9.26, report 38.5 s, kept 41.1 s). The check before it took 69 s because the repeater
had just been restarted (limit 90 s).

Limit: the faults are made inside the node, not on the air, so the link-level acknowledgement of a
"lost" confirmation still went back.

### 3. Rollback reported by the repeater itself: PASS

New firmware 0.9.25 (temporary build, never committed) restarts itself 4-6 s after boot, before it
can report. XIAO nRF52840, 0.9.24 -> 0.9.25 over the mesh. The boot guard swapped back, and 0.9.24
sent the rollback report by itself over the stored route: the host had "rolled back, running 0.9.24"
75.3 s after the last data, 0 confirmations sent. The web showed "Nothing was changed, the repeater
works as before / The new version did not start properly." 119 s after "Start update".

#### 6b. Same repeater at its own -9 dBm: fails as it should, after one bug was fixed

The repeater answers over LoRa but the fast link hears nothing. First run: after two such attempts
the third was refused with "An update is already running", and the web said only "Something went
wrong along the way". Cause: a start command from an earlier attempt was held up behind a route
search, reached the repeater late and started a session that the next attempt ran into. **Fixed**
(`170120f`, host only): "already running" no longer ends the job; the host asks again every 25 s
within the 120 s. Run again with the fix: three attempts, then "Nothing was changed, the repeater
works as before / The repeater did not answer. Move closer to it." plus the advice to choose
Slower, 116 s after "Start update". `cargo test -p maarse-host fwupdate`: 27 passed.

### 8. WisMesh Tag as sender: two faults found

Measured on the way to the 12 s question, with the Tag on **USB** as the host's radio:

- **A whole update from the Tag over USB fails.** Two of two full transfers stopped around block
  85 of 93 ("The sending radio does not answer"), then "The repeater did not answer". Only a resumed
  rest of 7 blocks got through. The sender kept sending until its hourly duty budget was empty.
- **The Tag loses USB data from the computer.** Streaming 213 KB of ignored frames and comparing the
  radio's own byte counter: the Tag was 64-192 bytes short in 3 of 3 rounds (whole USB packets),
  the XIAO nRF52840 lost nothing. With 1 ms+ between frames (separate writes, 2 ms and 6 ms gaps)
  the Tag lost nothing in 2.6 MB.
- Reading of the two: one lost packet corrupts a block; the sender keeps that block, the target
  rejects it for its checksum, and the sender sends the same bad block for ever.


**Host fix, tested (22:03):** the host now leaves 2 ms between firmware data frames
(`maarse-host/src/links.rs`). Tag on USB with released 0.9.22 as sender, full transfer to the XIAO
(own test file 0.9.32): ready 51.2 s, 381,044 bytes in 30.2 s (7 again), kept 143.2 s after the
start, web "The repeater is updated". Before the fix: 0 of 2 full transfers.

**Sender firmware fix, tested (22:11):** the sender now checks each block's checksum when the last
part has arrived and asks the host for it again (`firmware/common/src/ota/fast.rs`). XIAO with this
build as sender, a test-only host that damaged one byte of block 10 on its first sending (not
committed), target the XIAO 20 m away: the sender asked again, block 10 went a second time, and the
update ended "The repeater is updated" (33.1 s on air, 7 again, kept 188.7 s after the start).
In this run the route to the restarted repeater was not found for about two minutes (7
confirmations, 145 s from last data to kept); the searches went out every 10-20 s unanswered.
Not looked into further.

Second full run from the Tag over USB with the fixed host (22:23): 381,044 bytes in 31.8 s (1
again), kept 81.9 s after the start. `cargo test -p maarse-host`: 347 passed, 5 ignored;
`firmware/common` tests: 46 passed.

Android: the app's repeater update runs through the same host code (the radio is reached over the
app's modem bridge), so the host pacing applies there too and the firmware fix covers any radio the
phone sends through. A Tag on the phone's USB port was not tried (phone locked). No screen or
wording changed on either side.

#### Why the Tag was slower over Bluetooth: not answered

The nRF52840 firmware does not turn on Bluetooth Data Length Extension or the 2M PHY
(`firmware/nrf/src/main.rs`, the controller builder). That is a candidate. Measured from the PC
with a lab build, the difference was 0-30 %, and the PC's link is unlike the phone's, so nothing
was proven and nothing was changed. It needs a run from the phone.

### 5 and 7. Update from the phone in the background; nRF update over Bluetooth: NOT RUN

The phone was locked with a pattern the whole round. It also has no paired radio, and its saved
radio (`Maarse-b002`) is none of the radios on the desk; the app retries that connection about
every 10 s. The nRF radios have their own Bluetooth codes. Nothing on the phone was changed.

## End state

All four radios (Heltec V4, WisMesh Tag, XIAO nRF52840, the XIAO 20 m away) run released 0.9.22,
idle, without administrators; identity, name, role and radio settings are the same as read out at
the start. Test keys, test images and test hosts are deleted. The installed host is still stopped,
as it was found.
