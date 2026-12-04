# Må:rse

**Text, pictures and voice between cheap LoRa radios, with no mobile network and no central server. When there is internet, the same network carries on around the world.**

![Status: prototype](https://img.shields.io/badge/status-prototype-orange) ![Rust, no heap](https://img.shields.io/badge/firmware-Rust%2C%20no%20heap-blue) ![Licence MIT or Apache-2.0](https://img.shields.io/badge/licence-MIT%20%2F%20Apache--2.0-green)

[Documentation](docs/index.md) · [Technical guide](docs/GUIDE.md) · [Full comparison](compare.md) · [Mesh Lab simulator](https://trixxor.github.io/maarse/simulator/) · [Denmark simulator](https://trixxor.github.io/maarse/denmark/)

## What is Må:rse?

Må:rse is an open LoRa mesh messenger. A board that costs €20–40 talks to your phone over Bluetooth and to other boards over several kilometres. No SIM card, no subscription, no account.

It takes MeshCore's best idea, only repeaters forward messages along a learned path, and adds what MeshCore does not have: the internet as a normal link, post offices that keep mail for people who are offline, hop-by-hop confirmation, files, voice and a much more private packet format. Firmware is written in Rust and runs directly on the radio chip (ESP32-S3 and nRF52840). A PC host, a web client and an Android app are included.

> **Honest status:** Må:rse is a working prototype (v0.9). It runs on boards on a desk and in a lab, with a PC host, a web client and an Android app. It has not been measured in the field, and the cryptography has not been reviewed by outsiders. MeshCore is mature and has real users. Må:rse is newer and does more, but it is unproven.

## Where Må:rse is better than MeshCore

| | MeshCore | Må:rse |
| --- | --- | --- |
| **Internet** | No built-in link. Only third-party bridges. | TCP and UDP backbone with a distributed hash table. To reach someone far away, your host looks them up and sends straight to the host near them. Only the recipient's radio area is woken up. |
| **Offline recipients** | A room server is a bulletin board. A *direct* message to someone who is offline is given up after a while. | Post offices: the message waits on hosts (three copies) or in a repeater's flash and is delivered the moment the recipient is back. The sender sees *delivered from mailbox*. |
| **Lost packets** | The route is learned once. A break is noticed only when no end-to-end acknowledgement comes back. | **Every hop confirms.** A lost packet is resent on the hop where it was lost, and a dead repeater triggers a route repair at once. |
| **Privacy** | Short hashes of the sender and the recipient are readable in the packet header. | The sender is never in the header. Direct messages have forward secrecy through a ratchet. |
| **Files and pictures** | No. | Up to 8 KB over LoRa, 1 MB over the internet. Transfers are paced, resumable and show progress. |
| **Voice** | No. | Codec2 voice messages over LoRa and Opus calls over the internet. |
| **Pages** | Room servers only. | `maarse://` pages served from a host: tiny compressed pages, not HTML, so a page can never run code on your device. |
| **No repeaters nearby** | You only reach people you can hear yourself. | Forest mode: handhelds that hear no repeater act as relays for up to 4 hops, and people on the move **carry** messages and hand them over when they meet the recipient. |
| **Spam** | Cap on flood hops. | Proof-of-work stamps on announces and path requests make spamming expensive. |
| **Public alerts** | No. | Signed warnings from trusted issuers, shown as a banner no chat message can imitate (like cell broadcast, but over the mesh). |
| **Long distance** | Chains of repeaters. | Anchor repeaters carry routes past 12 hops, and directional LoRa trunks between hosts act as backup when the internet is down. |
| **Apps** | Official app is closed source. | Web client, Android app, Windows service and tray app are all open source, in English and Danish. |
| **Operations** | Flash with a tool. | Signed firmware updates over USB, Bluetooth, Wi-Fi and the network from the host. A dedicated `maarse-server` with an admin dashboard for telemetry. |
| **Sensors and home** | Basic sensors. | Sensor nodes with a recipe designer, plus an MQTT bridge to Home Assistant. |

### The three that matter most

1. **Radio and internet are one network.** You keep the same address and the same encryption whether you talk through a hilltop repeater or across the sea to Oslo. MeshCore stops where the radio stops.
2. **Mail that waits for you.** Nobody has to be online at the same time, and nothing needs a login or a sync interval.
3. **Nothing leaks about who is talking.** The sender is not in the header, and every message uses a fresh key.

## Where MeshCore is still ahead

- **Maturity.** Real users, field experience, frequent releases and a large community. Må:rse has none of that yet.
- **Long radio-only routes without special repeaters.** One MeshCore route can hold up to 63 hops (with 1-byte path hashes; 32 or 21 with the longer hashes). A Må:rse route holds 12 hops; longer radio routes need anchor repeaters along the way (up to 64 hops in total), or the internet or a LoRa trunk. See [How far can a message go?](#how-far-can-a-message-go)
- **Years of repeater tooling.**
- **Dense cities.** With a repeater near every node, MeshCore's flooded first message is hard to beat. In our simulation the two deliver about equally well there.
- **Hardware coverage.** MeshCore runs on more boards. Må:rse is tested on the Heltec V4 and the Seeed XIAO nRF52840; others are supported but not yet tried.

Må:rse can also bridge a Heltec V4 as a [MeshCore gateway](firmware/meshcore-gateway/README.md), because the two use different radio protocols and cannot talk directly.

## How it works in short

- **Find the route once, then follow it.** A small path request is flooded and every repeater adds itself. The recipient picks the route with the best signal and sends it back. After that only the repeaters on the route transmit.
- **Confirm every hop.** Loss is repaired locally, not from the sender.
- **Host and DHT.** A PC, a Raspberry Pi or an ESP32 on Wi-Fi joins its radio area to the backbone.
- **Duty cycle enforced.** 869.525 MHz in the EU band, with listen-before-talk.

The design is tested in a [simulator of a national network](docs/denmark/README.md) that runs the real routing code: 96 % of messages arrive nationally, and 98 % of a traveller's mail reaches Bornholm with the internet down. Every claim above can be replayed in the [Mesh Lab](https://trixxor.github.io/maarse/simulator/), which also shows where the other designs win.

## How far can a message go?

The protocol allows 64 hops for one message. A learned route holds at most 12 hops, and an anchor repeater starts a new leg (a host on a computer or server is an anchor by default). A TCP link between two hosts counts as **one hop, whatever the distance**. An extreme example:

```text
phone ─Bluetooth─ handheld (not a hop)
  → 3 handhelds as relays in a forest (forest mode)   hops 1-3
  → 9 repeaters → anchor A                            hops 4-12    leg 1
  → 12 repeaters → anchor B                           hops 13-24   leg 2
  → 7 repeaters → host in Aalborg                     hops 25-31   leg 3
  ═ TCP backbone → host in Oslo                       hop 32
  → 12 repeaters → anchor C                           hops 33-44
  → 12 repeaters → anchor D                           hops 45-56
  → 8 repeaters → the recipient's handheld            hops 57-64
```

That is 63 radio hops and one jump over the internet. With 5-10 km per radio hop it is roughly 300-600 km of radio on top of a jump to anywhere on Earth. If the recipient is offline, the message waits in a **post office** and is delivered later as a new transmission with a fresh hop budget, and people on the move can **carry** it further.

**Honest limits:** this has only been reasoned from the protocol, never run. Every hop adds airtime and waiting, so a message this long takes longer than the 20-second wait for its acknowledgement, and the sender would send it again. Everyday routes are a few radio hops on each side of the backbone.

## Get started

```text
1. Install Rust: https://rustup.rs
2. Start a host with the web client:
     Windows:  scripts\start-host.bat
     Linux:    ./scripts/start-host.sh
3. The browser opens http://127.0.0.1:8080 and connects.
```

Flash a radio with `scripts/build-firmware.ps1 <board> -Flash` (Windows) or `scripts/build-firmware.sh <board> flash` (Linux), with `heltec-v4`, `xiao-esp32s3`, `xiao-nrf52840` or `wismesh-tag`. Without a toolchain, use the web flasher at `http://127.0.0.1:8080/flash.html` (Chrome or Edge). Running your own backbone server, the Android app, the Windows service and everything else are in the [technical guide](docs/GUIDE.md).

## Roadmap

- Field measurement of range and power
- External review of the cryptography
- The phone as its own node, and a gateway to Reticulum
- Alerts: revocation lists and two-person signatures

## Licence

Code under MIT or Apache-2.0, at your option. The [protocol specification](docs/protocol-spec.md) is under CC-BY 4.0.
