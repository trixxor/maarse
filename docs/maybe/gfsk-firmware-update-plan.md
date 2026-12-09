# Firmware update over a short GFSK window (plan)

Status: proposal, 2026-12-09. Nothing built. Numbers marked *calculated* are
not measured yet.

## Decision so far (2026-12-09)

The user: the updater always stands right next to the repeater, so range is
not an issue. That makes GFSK at the highest rate the choice, sent in one go:

- **Default:** GFSK ~100-150 kbps in the 10 % band (869.4-869.65 MHz, max
  250 kHz), low transmit power (we are close, and it disturbs the mesh less).
  Heltec image ~1 min, nRF ~30 s; 6 minutes of budget leaves plenty of room
  for retries.
- **Maybe:** GFSK 300 kbps (SX1262 maximum) in 865-868 MHz (25 mW, 1 %
  = 36 s per hour; band rules to be verified). Heltec ~20-25 s, nRF ~10 s,
  and off the mesh channel, but little room for retries.
- At these rates the bottleneck may be the sender's feed (phone -> Bluetooth
  -> radio) or the nRF flash write speed, not the air. Sender should hold the
  whole image before it starts.
- The range table and link test below matter less; the safety part
  (rollback + Confirm) is unchanged and still comes first.

## Who updates whom (options)

The user, 2026-12-09: when the update starts from a phone, the phone may
always stream the file (the pocket radio does not have to hold it).

### Mobile to fixed (a person is at the mast)

| # | Path | Notes |
|---|---|---|
| M1 | Phone -> Bluetooth -> pocket radio -> GFSK -> repeater | Main case. Phone streams; any pocket board works. If Bluetooth is slower than the air, the GFSK rate is lowered to match. |
| M2 | Laptop -> USB -> radio -> GFSK -> repeater | Fastest feed, no Bluetooth limit. Same flow in the PC web client. |
| M3 | Phone -> Bluetooth straight to the repeater | Only for repeaters at ground level or indoors (does not reach 50 m up a mast). Exists today. |
| M4 | "Drive-by": the phone has an approved update queued and offers it when the pocket radio hears an outdated repeater with a strong signal | Later. Still needs a tap to start. |

Confirm: the phone sees the repeater come back on LoRa with the new version
and confirms within the flow (the person is there and can see it).

### Fixed to fixed (nobody at the mast)

| # | Path | Notes |
|---|---|---|
| F1 | Anchor / host with a radio on USB -> repeater it can reach | Host streams over USB, fetches from GitHub or own build. Unattended, for example at night. The host confirms automatically when the repeater answers over LoRa with the new version and its neighbours are back. |
| F2 | Repeater -> neighbour repeater of the same board ("cascade") | The updated and confirmed repeater sends its own running image. Every receiver checks the signature itself and trusts no neighbour. Same board only. |
| F3 | Heltec repeater -> nRF neighbour (another board) | The Heltec holds the foreign image in its spare slot (only allowed when it is not on trial). An nRF cannot hold a Heltec image, so only this direction. Later. |
| F4 | Repeater with a Wi-Fi modem link | Already exists over the host (no radio transfer). |

Range matters again for fixed to fixed: masts are usually far apart. The
rate is chosen from a link test: GFSK 100 kbps when close, lower GFSK or
LoRa SF5-SF7 at 250 kHz for long hops. A Heltec image over SF7/250 needs
about 20 min of airtime, so about 4 hours at 10 % (360 s per hour):
fine for an unattended night update.

Rules for fixed to fixed:

- Only images the owner has signed and marked "rollout allowed".
- Canary first: one repeater, then a waiting time (for example 24 h)
  before the cascade continues.
- At most one repeater in each area on trial at a time, so a bad firmware
  can never take down the backbone at once.
- Automatic Confirm only if the new firmware exchanges packets both ways
  with the same neighbours it had before the update. Otherwise it falls back.
- A rollback anywhere stops the whole rollout and tells the owner.

Order: M1/M2 first (a person is present, safest), then F1, then F2/F3.

## Space (measured 2026-12-09 on main 7325136)

| Board | Image | Compressed (zlib -9) | Room for the new image | Free code space |
|---|---|---|---|---|
| Heltec V4 | 1,323,376 B | 857,538 B | 2 MB slot (~0.77 MB to spare) | plenty |
| XIAO nRF52840 | 366,402 B | 280,650 B | 397,312 B staging | ~31 KB |
| WisMesh Tag | 376,866 B | 288,849 B | 397,312 B staging | ~20 KB |

- The Heltec image has more than doubled since 2026-11-14 (602 KB). It still
  fits, but keep an eye on the 2 MB slot.
- Heltec at ~100 kbps: ~2 min, ~1.3 min compressed. At 300 kbps in the 1 %
  band the uncompressed Heltec image does not fit the 36 s per hour: another
  reason for the 10 % band.
- nRF: no room for a third copy (old + new + running) in internal flash. Fix:
  swap app and staging page by page instead of copying, so the old firmware
  ends up in staging and is the fallback. Needs a small boot guard, no extra
  space.
- Sender: an nRF radio in the pocket cannot hold a Heltec image (388 KB
  staging). Either stream from the phone over Bluetooth (needs ~12 KB/s or
  more, not measured yet) or use a Heltec as the pocket radio.
- ESP stack is tight (see stack_probe); GFSK buffers must not be large
  statics on the stack.

## Idea

Plain LoRa is too slow for firmware (OTA over LoRa was shelved on
2026-11-14). The SX1262 in every Må:rse board can also do GFSK, which is
much faster but reaches less far. So: two radios that can hear each other
well agree over normal LoRa to switch to GFSK for short, scheduled bursts,
move the image, go back to LoRa between bursts, and install only when the
image is complete and verified. If the new firmware does not prove itself,
the node returns to the last good firmware on its own.

Typical use: the owner drives or walks near a repeater on a mast with a
phone or PC and a radio in the pocket (phone -> Bluetooth -> own radio ->
GFSK -> repeater). Bluetooth straight to the mast rarely reaches 20-30 m up
through a roof; GFSK on the LoRa antenna does.

## What exists today (checked in the code)

- Signed images: `maarse-crypto/src/ota.rs` manifest (signature + SHA-256,
  board id, downgrade flag). Resumable: the OTA meta page keeps a bitmap of
  finished blocks.
- Transports: OtaBegin/Chunk/End/Status over USB, BLE, Wi-Fi modem link and
  LoRa Remote. Host job engine in `maarse-host/src/fwupdate.rs`, UI on web,
  server dashboard and Android.
- ESP32-S3 (`firmware/esp/src/ota.rs`): two app partitions of 2 MB. **But**
  the running app marks itself valid at start-up (`mark_booted`), and the
  bootloader is not built with rollback. So a firmware that boots but has a
  broken radio stays forever. The fallback only covers an image the
  bootloader rejects outright.
- nRF52840 (`firmware/nrf/src/ota.rs`): app copies the staged image over
  itself from RAM (~10 s). The old firmware is gone after that; no
  fallback. Power loss during the copy = UF2 rescue on site.
- Radio: `lora-phy` only drives LoRa mode. GFSK needs our own SX126x
  commands (SetPacketType GFSK, modulation/packet params, sync word, CRC,
  whitening). The command set is small.
- Trial-and-confirm already exists for remote SetRadio
  (`maarse-core/src/radiotrial.rs`): change, run on trial, roll back unless
  confirmed. The same pattern fits both the GFSK window and new firmware.

## Expected numbers (*calculated*)

Default radio: 869.525 MHz, 125 kHz, SF9, 10 % duty cycle band
(869.4-869.65 MHz, 500 mW ERP). The **sender** pays the duty cycle; the
receiver only sends short acks.

**Correction (2026-12-09):** the duty cycle is counted per hour
(`maarse-core/src/duty.rs`: 10 % of 3,600 s = 360 s of sending per hour,
available at once). A transfer that needs less than ~6 minutes of airtime
can therefore be sent in one go, without pauses. The first version of this
table spread the airtime evenly and was far too pessimistic.

| Link (in the 10 % band, max 250 kHz) | Raw rate | nRF image 323 KB | Heltec image 602 KB | Link margin vs SF9/125 |
|---|---|---|---|---|
| LoRa SF9/125 (normal) | 1.8 kbps | ~6 h | ~11 h | - |
| LoRa SF5/250 | 31 kbps | ~2 min, one go | ~3.5 min, one go | ~15 dB less |
| GFSK 100 kbps | 100 kbps | ~30 s, one go | ~1 min, one go | ~25-30 dB less |

Compression (measured earlier: image to ~78 %) cuts about a fifth. Going
wider than 250 kHz (LoRa 500 kHz, GFSK 300 kbps) means leaving the 10 % band
for a 1 % band at 25 mW: much shorter range, not worth it.

**Consequence:** LoRa SF5 at 250 kHz already gets a whole image across in
a few minutes, with better range than GFSK and with the radio driver we
have (`lora-phy` and `radio.rs` already handle SF5 and per-job settings).
GFSK only buys the last factor of ~3 in speed at a large cost in range and
a new driver. Recommended order: SF5/250 first, GFSK only if measurements
show it is needed.

Range is the price. GFSK at 50 kbps has very roughly 15-25 dB less link
margin than our SF9 (datasheet level, must be measured). In open terrain
20 dB is about a tenth of the distance: a 10 km LoRa link becomes about
1 km of GFSK. GFSK is a "nearby" tool, not a network-wide one.

Upper limit: the band is 250 kHz wide, so GFSK must stay at about
100 kbps or below (deviation and bit rate together must fit).

## The flow

1. **Link test over LoRa.** The updater (admin, signed admin list as for
   remote admin) asks the target for its RSSI/SNR of the updater. The host
   picks a GFSK bit rate with ~10 dB margin, or says "too far for a fast
   update, move closer".
2. **Window offer (signed, over LoRa).** `OtaWindow{session, manifest hash,
   bit rate, start in N s, burst length, pause length}`. The target answers
   with accept + its resume bitmap. Refused if: not an admin, the node is
   in a firmware trial, battery low, or too many windows today.
3. **One go (preferred, see the correction above).** The host first checks
   that the sender has enough duty budget left this hour. Both switch to the
   fast setting (SF5/250 or GFSK), the whole image is sent with bitmap acks,
   and both return to LoRa. The repeater is away from the normal channel for
   a few minutes, once. Hard cap (for example 6 minutes) and back to normal
   at once if nothing is heard for 10 s. Resume from the bitmap if cut off.
   **Bursts (only if one go is not possible).** Both switch to GFSK at the agreed time for a short burst
   (for example 6 s), the sender sends blocks, the target acks a bitmap, both
   go back to LoRa for the pause (for example 54 s). The repeater serves the
   mesh in the pauses, and the sender's duty cycle recovers. If the target
   hears no GFSK frame within a few seconds of a burst start, it goes back to
   LoRa at once. Every burst ends on LoRa no matter what.
4. **Verify.** When the bitmap is full: signature + SHA-256 + board id, as
   today.
5. **Install on trial.** Reboot into the new firmware in trial state.
6. **Prove and confirm.** The new firmware runs a health check (radio up,
   LoRa frames received, storage readable) and the updater must reach it
   over normal LoRa through the mesh and send Confirm. That proves the radio
   still works with the rest of the network. Only then is the image marked
   good.
7. **Roll back** if: the firmware crashes or hangs (watchdog) before it is
   marked good, or no Confirm arrives within for example 15 minutes. The
   node goes back to the last good firmware by itself.

Rules: no new update is accepted while a firmware is on trial (so the
fallback slot always holds the last confirmed firmware). Downgrade stays
blocked unless the signed manifest allows it.

## Security

- Only signed images (release key or the owner's build key, as today).
- Only admins on the node's signed admin list can open a window: otherwise
  anyone could make repeaters deaf on LoRa by asking them to switch.
- Session id + nonce in the window offer against replay; a window limit per
  day; short bursts with mandatory return to LoRa.
- GFSK frames carry the session id and a short MAC so stray GFSK traffic is
  ignored. The image itself needs no encryption (it is public), only the
  signature.
- LoRa CAD does not detect GFSK, so GFSK bursts use RSSI listen-before-talk
  and stay short to limit collisions with LoRa traffic on the same band.

## Fallback chain (what brings the node back)

Today both boards have a hardware watchdog (`firmware/common/src/health.rs`,
60 s), fed only while the node and radio loops are alive. On its own it only
restarts the board, into the same firmware. The plan ties it to the trial:

| Fault in the new firmware | What catches it | Result |
|---|---|---|
| Image damaged or wrong board | signature + SHA-256 + board id before install | not installed, old firmware keeps running |
| Power lost during the transfer | block bitmap | old firmware keeps running, transfer resumes |
| Power lost during install (nRF swap) | swap journal in the boot guard | swap finishes or is undone at next start |
| Crashes, panics or restarts before Confirm | any restart during the trial counts as a failure | back to old firmware at the first restart |
| Hangs (loops stop) | hardware watchdog -> restart | back to old firmware |
| Runs, but radio broken or not on the network | Confirm over normal LoRa missing after ~15 min | firmware marks itself bad and restarts into old |
| Runs and is confirmed | - | marked good; becomes the new fallback |

ESP (decided 2026-12-09): no new bootloader. The stock espflash bootloader
has rollback off, but it should still skip an otadata entry marked Invalid
(to be proven on the Heltec first). The app does the trial itself: state New
at first start -> PendingVerify; finding PendingVerify at start means the
trial run restarted -> mark Invalid and restart into the old firmware. Confirm
marks it Valid. nRF: the boot guard does it (later).

## "Good firmware" per board

- **Heltec / ESP32-S3:** build and ship our own ESP-IDF bootloader with app
  rollback on, and stop `mark_booted` from marking the app valid at boot:
  mark it only after health check + Confirm. Needs one USB flash per board
  for the new bootloader (the bootloader is never updated over the air).
  Room is plentiful (8 MB flash).
- **nRF52840 (XIAO, WisMesh Tag):** no rollback today and very little
  flash (XIAO ~9 KB free). Options: (a) swap app and staging page by page
  instead of copying, plus a tiny "boot guard" in front of the app that swaps
  back after failed trial boots, resumable after power loss; (b) keep the old
  image in external flash where the board has it (the XIAO has 2 MB QSPI;
  check the Tag); (c) leave nRF out of remote updates and update it on site
  over Bluetooth/USB. Recommendation: (c) first, (a) later if needed.

## Stages

0. **Measure first (radio lab).** Raw GFSK on two boards: packet loss and
   throughput at 9.6 / 50 / 100 kbps against distance, side by side with
   SF9. Go/no-go on the range assumption. Follow radiolab/RULES.md.
1. **Safety for all updates.** ESP rollback bootloader, trial + Confirm for
   firmware (reuse the radiotrial pattern), health check, watchdog, "no new
   update while on trial". This also makes today's USB/BLE/Wi-Fi updates
   safer, and should come first regardless of GFSK.
2. **Fast window on LoRa SF5/250**, sent in one go, reusing the existing
   block bitmap for resume. No new radio driver.
2b. **GFSK driver** next to lora-phy (own SX126x commands), only if stage 0
   shows SF5/250 is too slow for real use.
3. **Host + both clients**: "Update nearby repeater" flow with link test,
   estimated time, progress, Confirm. Web client and Android together.
4. **Compression** of the image (small, measured gain).
5. **Maybe later:** delta updates; fixed nodes passing a confirmed update on
   to neighbour repeaters, one canary first, then the rest.

## Open questions

- Which boards actually sit on masts? If it is mostly Heltec, stage 1 is
  cheap and nRF can wait.
- Measured GFSK range on our antennas (stage 0 decides).
- Is a 15-minute Confirm deadline right for a repeater that is only reached
  over several hops?
