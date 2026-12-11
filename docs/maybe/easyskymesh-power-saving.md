# EasySkyMesh power saving: what it is and whether Må:rse should look at it

Type: research note. Status: idea. Date: 2026-12-11.
No code was changed. Web content below is treated as data; numbers are the vendor's own unless stated.

## 1. What EasySkyMesh does

EasySkyMesh is a community firmware distribution built on **MeshCore** (not Meshtastic, not its own protocol). The fork
`IoTThinks/MeshCore` is MIT-licensed (the repository page lists `license.txt`; the licence text itself was not read) and
the authors send changes upstream as pull requests. Sources: https://easyskymesh.com/,
https://github.com/IoTThinks/EasySkyMesh/releases, https://newreleases.io/project/github/IoTThinks/EasySkyMesh/release/PowerSaving17,
https://wiki.seeedstudio.com/easyskymesh_wio_tracker_l1/.

How it saves power (from the release notes, three layers):

1. **MCU sleep.** The repeater sleeps and wakes on a LoRa interrupt, handles the packet, stays up about 5 s, then sleeps
   again (PowerSaving 11). This alone takes a RAK4631 repeater from 8.8 mA to 6.0 mA.
2. **Radio RX duty cycling ("RXPS", PowerSaving 17).** The SX126x radio sleeps most of the time and wakes in short listen
   windows to catch a **preamble**; on a preamble it stays on and receives the packet. Levels 1-10
   (`set radio.rxps`); `balanced` is level 5. Preamble is fixed at 16 symbols (SF above 8) or 32 (SF 8 or lower);
   the 32-symbol option only works with MeshCore 1.16-based firmware. Custom timing: `set radio.rxps <rx_us> <sleep_us>`.
3. **Smaller items:** front-end module (FEM) RX gain off on some Heltec boards, GPS power saving, a beta fix for clock
   drift on repeaters (the clock drifts while asleep, so it is corrected with an offset).

Roles covered: repeaters, room servers and BLE companions. It is on by default for fresh installs.

**Measured (vendor, Uni-T 890C multimeter, current fluctuates within the range):**

| Board (repeater) | Off | Balanced RXPS | Level 10 |
|---|---|---|---|
| RAK4631 | 8.8 mA | 2.4-5.8 mA | 0.9-6.0 mA |
| Heltec T114 | 14 mA | 3.4-7.5 mA | 1.6-7.3 mA |
| Heltec v4.2 (FEM always on) | 50 mA | 9.9-13.9 mA | 8.0-13.4 mA |

**Marketing / unproven:** "up to 5x longer battery life" (no baseline or conditions), "18 days" on a tracker (Seeed wiki),
"better resistance to cell-tower interference" (no data). **No packet-loss figure is published** for any RXPS level, and
the notes say RXPS is beta and not for hard-to-reach devices. The measured savings are real but modest at the
recommended setting (about 2x on the radio side, about 1.5x from MCU sleep); 5x is the best case at level 10.
My inference (not stated by the project): a duty-cycled receiver only works if the listen window plus sleep time fits
inside the preamble, so the saving is bounded by the preamble length, which is why they insist on 16 or 32 symbols.

## 2. What Må:rse does today

- No receive duty cycling. The radio loop (`firmware/common/src/radio.rs`) puts the SX126x in `RxMode::Continuous`
  whenever it is not sending. No MCU deep sleep in relay/handheld nodes.
- The only real sleep is the **sensor node** (`RADIO_SLEEP`, radio sleeps until woken, wake on pin, `firmware/nrf`
  `sensor.rs`); it sends on wake and is not a relay. The watchdog is told not to restart sleeping sensors.
- Energy awareness is in routing, not in the radio: battery voltage maps to Full/Ok/Low/Critical
  (`maarse-core/src/battery.rs`); repeaters with low battery wait longer before relaying.
- Airtime work (`docs/maybe/airtime-optimisation.md`) lowers energy indirectly (fewer announces and path requests; hash-chain
  beacons -60 % announce airtime). It records that preamble 16 exists "so that receivers that wake periodically can catch a
  packet", that simulation showed sleepy handhelds are not worth it, and proposes preamble 8 for the always-on network.
  Preamble 8 and RX duty cycling pull in opposite directions: the same setting cannot serve both.
- All nodes share one frequency/SF/preamble, so a preamble change is network-wide.

## 3. What fits and what does not

**Worth adopting (small, local, no protocol change):**

- **MCU light sleep between packets on non-relaying, battery-only nodes** (handheld/Tag, sensors that stay on). The wake
  source is the radio interrupt, so no packet is missed and no clock sync is needed. This is the "6 mA from 8.8 mA" part:
  cheap and loses nothing.
- **FEM/LNA control** on boards where the RX amplifier stays powered (Heltec V4 class): EasySkyMesh's numbers show the
  FEM can dominate (50 mA vs 14 mA). Worth a bench check on our Heltec V4 regardless of sleeping.
- **Measure before deciding:** we have no current figures for our own firmware in the docs.

**Does not fit, or only with a clear price:**

- **RX duty cycling on relays/repeaters/anchors.** A node that sleeps part of each preamble window misses weak packets
  (SNR margin shrinks, and Må:rse runs at the edge: flood relays, path requests, acks all rely on hearing every hop).
  A missed ack triggers a retransmission and more airtime for everyone, which can cost more than the energy saved.
  EasySkyMesh publishes no loss numbers, so we cannot assume it is safe.
- **Preamble conflict.** RXPS needs 16 symbols (or 32); our airtime plan wants 8. One preamble for the whole net means we
  pick either -7 % airtime or sleepy receivers. Going to 32 costs about +66 ms per packet at SF9 on every packet.
- **Sleeping handhelds cannot be reached or relay.** With duty cycling they are reachable but lossy; with deep sleep they are
  not reachable at all until they wake. Delivery delay becomes the wake interval, unless a post office holds the message
  (host keeps, radio carries) and the handheld polls on wake. That would be a new "wake and fetch" step in the
  post-office/carry flow and a UX change (messages arrive in bursts). A carry node that sleeps cannot carry.
- **Clock sync over LoRa.** Sleeping drifts the clock; MeshCore patches it with an offset. We use timestamps in announces and
  signatures (replay checks), so drift handling would be needed if any node sleeps for long periods. Smaller issue
  for light sleep (the timer keeps running).
- **Mixed-mode nets.** EasySkyMesh itself warns that 32-symbol preamble only works with matching firmware. We only support
  the newest firmware, so this is acceptable for us, but it is a flag-day change to radio settings.
- **Not a Må:rse feature that helps phones/hosts:** when the phone or computer is the node, the radio is only its modem, so
  radio sleep there is a modem setting and must not change the node mode.

## 4. Recommendation

**Look at it later, in two small steps; not RX duty cycling now.**

First experiment (bench only, two boards, no network change, needs your approval to touch radios):
1. Measure current with a USB power meter on one Heltec V4 and one XIAO/Tag running today's firmware, idle in RX, at the
   shared settings (baseline we lack today).
2. On a test build, try only MCU light sleep with radio-interrupt wake plus FEM RX-gain off on a handheld, and re-measure.
   Success criterion: at least 30 % lower idle current with zero extra lost packets in a 1000-packet exchange at the weakest
   SNR the net works at.

Defer RXPS (radio duty cycle) until that number shows it is worth it and the preamble decision (8 versus 16/32) is settled;
if tried, only for a handheld role, never for relays, anchors or post offices.
