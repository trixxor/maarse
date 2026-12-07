# How to use Må:rse with ATAK (Android)

> **Type:** how-to · Goal: see your Må:rse contacts on ATAK's map and send and read direct messages from ATAK, over the LoRa mesh. Status: **working copy, not released. Unit-tested translation; not yet tried against a real ATAK.**

## What you get

- Må:rse contacts that have a position (plus your favourites and nicknamed contacts) appear on ATAK's map and in its contact list.
- A direct message that arrives in Må:rse also shows up in ATAK as a chat message from that contact.
- A direct chat message you write to such a contact in ATAK is sent as a normal Må:rse direct message (end to end encrypted, over LoRa).
- ATAK's own position becomes your shared position in Må:rse, when position sharing is on and ATAK has reported a position in the last two minutes.

Messaging in Må:rse itself is unchanged: the message still lands in the Må:rse conversation and notifies as before. Group channels (for example `#public`) are **not** shown in ATAK, and ATAK group chat ("All Chat Rooms") is not sent to Må:rse.

## Steps

1. In Må:rse open **Me > ATAK (under "Other apps")** and switch on **Connect to ATAK**. The bridge listens on `127.0.0.1:4243` and sends to `127.0.0.1:4242`.
2. In ATAK, open **Hamburger menu > Tools > Settings > Network Preferences > Network Connection Preferences > Manage Inputs/Outputs** and check that an input of type UDP on port 4242 exists (ATAK has it by default).
3. In the same place open the three-dot menu and choose **Add**, then **CoT Output**. Name it `Må:rse`, enter the address `127.0.0.1` (no port in this field), tick **Advanced Options**, choose **TCP** and set **Server Port** to `4243`. ATAK now passes its own position to Må:rse.
4. Wait up to 30 seconds: your Må:rse contacts appear in ATAK. Tap a contact and choose **Chat** to write to them.

Different ports: **Settings > Advanced** shows the two ports under the ATAK card. Use ports from 1024 up; change the ATAK input and output to match.

## How it works

The bridge is part of the Android app and talks to ATAK only over loopback on the same phone (UDP into ATAK, TCP out of it); nothing is sent to a network. It translates Cursor on Target (CoT) events: a contact becomes a position event (`MAARSE-<address>`), a direct message becomes a GeoChat event. CoT itself is **never sent over LoRa**; only the text, name and position travel, as they always do.

## Limits and trust

- **Only apps on this phone can reach the bridge**, but any of them could write to the loopback port and so send a message in your name. The bridge accepts at most 10 messages a minute from ATAK, only to Må:rse contacts, and drops duplicates.
- ATAK shows no delivery receipt for messages sent over Må:rse; the Må:rse conversation shows the status.
- The bridge runs while the Må:rse app process runs (it does while connected, because of the foreground service).
- The PC web client has no ATAK bridge: ATAK on Android is the only target for now. WinTAK through `maarse-host` is not built.
- Verification: the translation is covered by `CotTest` (format, escaping, direct and group messages, hostile input). It has not been tried against a real ATAK, so the exact menu names above may differ between ATAK versions.
