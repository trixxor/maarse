# GFSK stage 0 notes (lab, 2026-12-09)

Status: stage 0 done; loss cause found 2026-12-09/10 (see "Result of the loss hunt" at the end,
which replaces the loss figures, the cause remarks and the recommendation below). Plan: docs/maybe/gfsk-firmware-update-plan.md.

## Done so far

- Vendored lora-phy got a cargo feature `raw` (firmware/vendor/lora-phy): `Sx126x::raw_write /
  raw_write_payload / raw_read / raw_rf_switch / raw_wait_irq` and `LoRa::radio_kind_mut()`.
  Off by default, so release builds do not change.
- nRF feature `gfsk-lab` (+ `gfsk-lab-slowspi` for the release SPI speed of 1 MHz; the lab
  default is 8 MHz): `firmware/nrf/src/gfsk_lab.rs` replaces the node with a text console on USB
  serial. Commands: `cfg`, `tx`, `rx`, `lora tx`, `lora rx`, `ver`.
- Host script: radiolab/tools/gfsk_stage0.py (run / lora / summary).

## How to rerun

Build (separate target dir so the normal build is untouched):

    cd firmware/nrf
    cargo build --release --features board-xiao-nrf52840,gfsk-lab --target-dir target-lab
    cargo run --release -q -p maarse-uf2 -- firmware/nrf/target-lab/thumbv7em-none-eabihf/release/maarse-fw-nrf dist-lab/lab-xiao.uf2

(same with `board-wismesh-tag`). Flash with scripts/flash-nrf.py. Run with the script above.

## Fdev / RX bandwidth choice

Band: 869.4-869.65 MHz, 250 kHz wide, centre 869.525 MHz. The radio has to keep its occupied
bandwidth inside that.

- Modulation index h = 0.5 (Fdev = bitrate / 4, the MSK-like minimum): narrowest spectrum.
- Carson bandwidth = 2 * Fdev + bitrate = 1.5 * bitrate:
  50 kbps -> 75 kHz, 100 kbps -> 150 kHz, 150 kbps -> 225 kHz (inside 250 kHz, 12 kHz to each edge),
  250 kbps -> 375 kHz and 300 kbps -> 450 kHz (outside the band: lab data points only).
- Gaussian filter BT 0.5 makes the real 99 % bandwidth about 1.0-1.1 * bitrate, i.e. narrower than
  Carson. The -20 dB width of GMSK at BT 0.5 is about 1.5 * bitrate, which for 150 kbps is the
  same 225 kHz. So 150 kbps is the limit in this band; 100 kbps leaves a clear margin.
  Not verified with a spectrum analyser (none on the bench).
- RX bandwidth (SX1262 filter, double side band) must pass Carson plus crystal error (TCXO, ppm,
  negligible): 50 kbps -> 117.3 kHz (0x0B), 100 kbps -> 234.3 kHz (0x0A), 150 kbps -> 373.6 kHz
  (0x11), 250/300 kbps -> 467 kHz (0x09). One step wider than the minimum (about 1.5 x Carson),
  costing a little sensitivity, which does not matter at < 2 m.

## Setup of the measurements

Source tree: branch fw-trial on 4006212 plus uncommitted work (lab code in firmware/nrf/src/gfsk_lab.rs and
the vendor `raw` feature). Boards: COM7 XIAO nRF52840 + Wio-SX1262 (A), COM12 WisMesh Tag (B), under 2 m,
and a second XIAO on the remote lab PC (about 20 m, through walls). Link: 64-bit preamble (cfg field),
16-bit preamble detector, 32-bit sync word, variable length, CRC 2 bytes, whitening, Gaussian BT 0.5,
h = 0.5 (Fdev = bitrate / 4), `SetRxTxFallbackMode` = STDBY_XOSC (`xr 93 30`; without it every packet pays
about 11 ms for the crystal start: 65 % air efficiency at 100 kbps instead of 95 %). Power -9 dBm (lowest)
for the bench. In band 869.525 MHz; 250 and 300 kbps at 868.3 MHz (outside the 10 % band, lab data point
only). Raw lines and exact command lines: radiolab/results/gfsk-stage0/ (raw-*.jsonl, *.console.txt,
SHA256SUMS, summary.md; tuning/ holds the parameter search). Each cell is one run of 1000 packets (n=1000,
loss = (1000 - received) / 1000); not repeated with restarted radios, so the verdict is "observed once".

Commands (fast SPI build): `GFSK_XR="93 30" python radiolab/tools/gfsk_stage0.py run <outdir> COM7 COM12 <label> 1000 255 0 <kbps:fdev:rxbw_hex:dbm:khz:preamble>...`
for example `50:12500:0B:-9:869525:64 100:25000:12:-9:869525:64 150:37500:0A:-9:869525:64
300:75000:09:-9:868300:64`. Remote board: `bridge.ps1 start`, port `socket://127.0.0.1:7001`.
LoRa check: `python radiolab/tools/gfsk_lora_ref.py <outdir> <portA> <portB> 5`.

## Results (255 byte packets, back-to-back, 8 MHz SPI, bench < 2 m, -9 dBm)

| kbps | TX KB/s | air efficiency | XIAO -> Tag loss | Tag -> XIAO loss | RSSI dBm |
|---|---|---|---|---|---|
| 50 | 5.73 | 97 % | 4.2 % | 0.0 % | -57 / -61 |
| 100 | 11.17 | 95 % | 9.2 % | 0.1 % | -58 / -61 |
| 150 (rxbw 234 kHz) | 16.34 | 92 % | 11.9 % | 0.1 % | -58 / -61 |
| 250 (868.3 MHz) | 25.9 | 88 % | 25.7 % | 0.1 % | -56 / -59 |
| 300 (868.3 MHz) | 30.4 | 86 % | 4.3 % | 0.0 % | -54 / -57 |

- No CRC errors at all on the bench and `bad` = 0: every lost packet is a packet the receiver never
  detected (the chip's own GetStats counter agrees with ours). Losses are scattered (mostly single
  packets), do not depend on the pause between packets (0 to 5 ms), on SPI speed (1 MHz gives the same
  picture), on frequency (868.3 vs 869.525) or on the preamble detector length. Longer preamble and
  a narrower RX filter help a bit (preamble 160 bits: 200/200 and 186/200 in two runs); wide RX
  bandwidth (234-312 kHz) was worse than 187 kHz at 100 kbps.
- Direction matters: Tag as receiver loses 0.1-26 %, the XIAO as receiver 0-0.1 % on the bench. 20 m
  to the remote XIAO the losses were 18-55 % one way and 0-28 % the other way at 22 dBm with
  RSSI -63 dBm: that is a strong signal, so this is not a link-budget problem. Cause not found.
  Whatever the cause, the real protocol needs per-block acknowledgement and retransmit (selective
  ack) and cannot count on "one go without loss".
- 64 byte packets at 100 kbps: 8.7 KB/s (86 % air eff.), 0-0.8 % loss; at 300 kbps 20.8 KB/s.
  16 byte packets at 300 kbps: 9 KB/s, receiver kept up with about 285 packets/s.

20 m through walls (remote XIAO <-> COM7, 255 B, 1000 packets, 8 MHz SPI, in band 22 dBm, 300 kbps at
14 dBm / 868.3 MHz): see radiolab/results/gfsk-stage0/summary.md. Short version: RSSI -63 dBm at 22 dBm
(-72 dBm at 14 dBm / 300 kbps); losses 25 % / 1 % (50 kbps), 55 % / 28 % (100), 17 % / 0.4 % (150),
8 % / 0 % (300), first number = remote to local. At -9 dBm the signal is -95 dBm and 100 kbps fails
(99 % lost or CRC errors), 50 kbps loses 54 %: GFSK has about 35-40 dB less margin than LoRa SF9
(LoRa SF9/125 at 0 dBm over the same 20 m: -83 dBm, 10/10 packets received).

Receiver speed (nRF52840, SX1262 over SPI, lab loop: IRQ -> GetIrqStatus -> ClearIrq -> GetPacketStatus
-> GetRxBufferStatus -> ReadBuffer, 255 B):

| SPI | time per packet | capacity | note |
|---|---|---|---|
| 8 MHz | 0.70 ms (64 B: 0.52, 16 B: 0.45) | about 1400 packets/s = 360 KB/s | fits any rate with a lot to spare |
| 1 MHz (as in the release build) | 2.8 ms (64 B: 1.3, 16 B: 0.9) | about 350 packets/s = 90 KB/s | still above 300 kbps (37 KB/s); sender at 1 MHz drops to 24.5 KB/s at 300 kbps (69 % air eff.) |

So the nRF is not the bottleneck on the receive path, with either SPI speed. The nRF flash write is:
a page erase blocks the CPU for up to 85 ms (about 12 packets at 150 kbps); not measured here.
The chip holds one packet only, so the real driver needs a pause or flow control around page erases.

## Recommendation

- 100 kbps, Fdev 25 kHz, RX bandwidth 187.2 kHz (0x12), preamble 64+ bits: Carson bandwidth 150 kHz,
  clear margin inside the 250 kHz band; 11 KB/s means 370 KB in about 35 s, 1.32 MB in about 2 min
  (the Heltec image: use the 150 kbps setting, or compress). 150 kbps (Fdev 37.5 kHz, rxbw 234 or 312 kHz)
  gives 16 KB/s and fills the band edge to edge: only after a spectrum check.
- Use a 100-150 byte block size and acknowledge in groups with retransmit of the missing blocks. Plan for
  10-30 % first-pass loss.
- Keep the fallback mode XOSC and switch the RF switch only around TX/RX.

## What is left for the real driver

- Lasting driver (not a lab console): `Sx126x` raw access is only behind the lora-phy `raw` feature;
  the real one needs the same hand-over (`lora.init()` after GFSK restores LoRa; verified 10/10 LoRa
  packets after GFSK runs).
- Find the cause of the one-sided missed packets (Tag receiver, remote link): try AGC/RX gain registers,
  RX boosted gain off, a frequency offset between the boards, GetDeviceErrors, and a spectrum capture.
- Spectrum check of the occupied bandwidth at 100 and 150 kbps (no analyser used here).
- Block protocol with acks, flash write pauses, ESP32 (Heltec) side of the same code, power and duty
  budget (not counted here: the lab console does not enforce duty cycle).
- Repeat every cell twice with restarted radios (rule 6); only one run per cell exists.

## End state of the boards

COM7 XIAO, COM12 Tag and the remote XIAO were flashed back with the normal build of this branch
(MAARSE_FW_VERSION=0.9.18, MAARSE_RELEASE_PUBKEY b48635bf...) and answer the companion GetInfo frame.
Lab builds are removed again (target-lab*, dist-lab).

## Loss hunt (2026-12-09, second pass)

Tools added: `radiolab/tools/gfsk_loss.py` (one direction, per-board frequency offset, RX mode, extra
raw commands), `gfsk_map.py` (receive bitmap), `gfsk_cmd.py` (one console line); lab firmware got
`rxm` (continuous / single re-armed), `irqx` (count preamble / sync IRQs), `scan` (ambient RSSI
poll), `hi` (RSSI sampling while receiving), `reg`, `dev`, and a receive bitmap after RXDONE.
Raw data: radiolab/results/gfsk-stage0/loss/ (each raw-*.jsonl starts with the command line).

### Result of the loss hunt

Two separate causes.

1. **TX PA ramp time 200 us** (`SetTxParams` ramp byte 0x04, set by the lab code). With the XIAO as
   transmitter the Tag receiver misses packets without any preamble detection. 40 us (0x02) cures it.
   The lab code now uses 0x02. Why only this direction suffers is not known.
2. **A nearby transmitter on 869.525 MHz** (not identified; presumably other lab radios in use at the
   time). RSSI scans showed bursts of 0.28 s and 1.08 s at -38 dBm, up to 47 % of the time, and none at
   867.1 / 868.3 / 880 MHz. This explains the runs that swung between 0 % and 63 % within minutes and the
   long runs of consecutive losses. Scan before measuring (`gfsk_cmd.py <port> 25 "scan 15000 -88"`).

Ramp comparison, XIAO -> Tag, 868.3 MHz, -9 dBm, 150 kbps, two runs each (var3.sh):
10 us 0.2 / 1.2 %, 40 us 0.1 / 0.8 %, 200 us 11.3 / 9.3 %, 800 us 1.0 / 2.6 %.
100 kbps: 200 us 0.6 / 0.4 %, 40 us 0.1 / 0.2 %.

200 kbps at 869.525 MHz, Fdev 20 kHz, RX bandwidth 234.3 kHz, 255 B, 1000 packets (var5.sh, var6.sh):

| link | 40 us ramp (loss) | 200 us ramp (loss) |
|---|---|---|
| bench XIAO -> Tag (-9 dBm) | 0.3 / 0.1 / 0.0 % | 4.9 / 10.4 % |
| bench Tag -> XIAO | 0.0 / 2.9 / 0.0 % | 2.5 / 0.0 % |
| 20 m remote XIAO -> Tag (22 dBm, -60 dBm) | 0.0 / 0.0 % | 99.9 / 99.4 % |
| 20 m Tag -> remote XIAO (-64 dBm) | 0.0 / 0.0 % | 2.8 % |
| 20 m remote XIAO -> XIAO COM7 (-71 dBm) | 0.0 / 0.0 % | 0.0 % |
| 20 m XIAO COM7 -> remote XIAO | 5.5 (one burst) / 0.0 % | 0.2 % |

150 kbps (Fdev 37.5 kHz) at 20 m, 40 us, one run each: remote -> COM7 5.2 % (one burst), COM7 -> remote
0.0 %, remote -> Tag 0.1 %, Tag -> remote 1.7 %.

TX rate at 200 kbps: 21.8 KB/s (93 % of air time).

Occupied bandwidth in 869.400-869.650 MHz (250 kHz), centre 869.525, Carson = 2 x Fdev + bitrate:
Fdev 20 kHz -> 240 kHz (869.405-869.645, 5 kHz margin each side); Fdev 25 kHz -> 250 kHz (no margin, so
not recommended, although it measured as well). RX bandwidth 234.3 kHz (0x0A) did better than 312 kHz
(0x19: 5.1 % and 1.9 % XIAO -> Tag). Not checked with a spectrum analyser; the margin is also eaten by
crystal error (a few kHz at worst).

**Recommended setting (replaces the recommendation above):** 200 kbps, Fdev 20 kHz, Gaussian BT 0.5,
RX bandwidth 234.3 kHz, preamble 64 bits, **PA ramp 40 us**, fallback STDBY_XOSC, selective
retransmit (other transmitters still cause bursts).

Ruled out as the cause: transmitter frequency offset up to +-30 kHz, RX re-arm / single vs continuous RX,
preamble detector length including off, RX boosted gain, RX regulator mode, signal level (+19 dB),
device errors (GetDeviceErrors = 0). A preamble of 256 bits or TX regulator LDO only reduced the loss.

Not done: 20 m at 100 kbps, LoRa SF5 / 250 kHz comparison (skipped, speed target met), spectrum check,
ESP32 (Heltec) side.

End state 2026-12-10: COM7, COM12 and the remote XIAO run the normal build of this branch
(0.9.18, release key b48635bf...) and answer GetInfo; lab targets and UF2 files removed.
Note: the lab firmware reboots (watchdog) if a `scan` lasts longer than about 40 s.
