# Threat model

> **Type:** explanation · **Reader:** a reviewer or operator deciding how far to trust Må:rse · **Status:** `released`, written 2026-11-27 from the [protocol specification](../protocol-spec.md), the [security review of 2026-11-20](../security-audit-2026-11-20.txt) and the code. **The cryptography has not been reviewed by an external cryptographer**, and the forward-secrecy ratchet is a draft. Do not rely on Må:rse where a break would cause harm.
>
> This page states the protection **and the remaining trust boundary** for each area. Where the project has not decided or measured something, it says so.

## What is being protected

| Asset | Where it lives |
| --- | --- |
| Message content | in packets, in post offices, in carriers, in history on hosts |
| Identity keys (Ed25519 + X25519) | `maarse-data` on hosts, flash on boards (the settings page and its spare sector), the app's data |
| The recovery phrase (24 words) | the user's own storage |
| Who talks to whom, when and from where (metadata) | visible on the air and on the backbone, see below |
| Availability of the network | radio channel, repeaters, backbone hosts |
| Firmware and release integrity | signed images and releases |
| Admin access to servers and hosts | admin password, access key |

## Who the adversaries are

| Adversary | Can do |
| --- | --- |
| **Passive listener on the radio** | Hears every LoRa packet in range, including headers |
| **Malicious repeater or backbone operator** | Sees and can drop, delay or replay packets it forwards; sees destinations and routes |
| **Malicious post office or carrier** | Holds sealed messages for others; can delete or withhold them |
| **Someone with a channel key** | Reads and writes in that channel as anyone |
| **Flooding or spamming node** | Tries to exhaust airtime, post offices or the node table |
| **Local attacker on the same machine or network as a host** | Reaches loopback and LAN web listeners |
| **Supply-chain attacker** | Tries to deliver bad firmware or a bad release |

Out of scope: an adversary who controls a user's device or can force the user to
unlock it; jamming the radio band (nothing in the protocol can prevent it);
traffic analysis by someone who can observe many places at once.

## Protections

| Area | Protection | Trust boundary that remains | Spec |
| --- | --- | --- | --- |
| Direct messages | End-to-end encrypted (static seal, Noise `X`-style); the sender address is masked and only the recipient learns it; messages are authenticated | No external review; the destination address is in clear in the header | [6.2](../protocol-spec.md#62-static-seal-direct-messages-without-a-session), [3.1](../protocol-spec.md#31-layout) |
| Forward secrecy | Ratchet between contacts that support it | **Draft.** A leaked current key exposes the current session. Mail in post offices has forward secrecy with one week's granularity between nodes that have exchanged a message in the last week and both run 0.9.13 or later (radios only while they know the time, and for four contacts): the recipient erases a week's key after about three weeks. Otherwise it is sealed with the static format and has none | [6.3](../protocol-spec.md#63-forward-secrecy-ratchet-draft), [8.1](../protocol-spec.md#81-post-offices-deposit-mailsync) |
| Delivery status | A recipient confirms only a message it opened, with an 8-byte proof only the two parties can compute. A host post office deletes mail it delivered only on the recipient's signature (since 0.9.14) | Older recipients are confirmed by anyone who heard the message. Deposits to a post office and file chunks have no proof. A post office still deletes on any acknowledgement for older recipients, for stored messages of 190-196 bytes, and in a radio's flash mailbox | [5.5](../protocol-spec.md#55-end-to-end-acknowledgement) |
| Session state and replays | Hosts save the sending chain to disk before a message leaves, and send nothing if they cannot also save a counter outside the data folder. A `sessions.bin` that does not fit that counter (restored, moved, or the counter lost) is thrown away. Hosts and radios ignore messages already received (radios the last 24). A packet that does not fit a session does not replace it: the session is tested first (all since 0.9.13). A replaced session is kept until the contact has used the new one (since 0.9.14) | A restore that brings the counter back too (whole-disk snapshot) is not detected. A replayed old init that a node has forgotten (replay cache and four remembered init keys) can replace a session until the contact is heard from again | [6.3](../protocol-spec.md#63-forward-secrecy-ratchet-draft) |
| Bluetooth to a radio | A 6-digit code with Bluetooth LE Secure Connections; with the factory code only a new one can be chosen; guessing is slowed (tried on a Heltec V4 with an Android phone) | Until the owner has chosen a code, anyone in range can do so with the factory code. A fixed passkey can be learned by someone who interferes with pairing | [9.8](../protocol-spec.md#98-the-bluetooth-code-2026-11-27) |
| Files on a host | The data folder and secret files are for the owner only on Unix; the Windows service limits its folder to SYSTEM and administrators | Not encrypted on disk | – |
| Man in the middle | 60-digit safety number that two people can compare | Only works if people actually compare it | [6.1](../protocol-spec.md#61-identities) |
| Channels | Symmetric encryption with the channel key | Public and `#hashtag` channel keys are derived from the name, so anyone can read them. **The claimed sender is not authenticated**: a key holder can write as anyone ([decision 0008](../decisions/0008-channel-sender-signing-later.md)) | [6.4](../protocol-spec.md#64-channels) |
| Games between two contacts (source after 0.9.22, not released) | Moves travel in direct messages; only the authenticated contact's moves count, each side checks every move, moves are chained to the state before, hidden choices use commit-reveal | A player can use a computer program or stop answering; the web client's saved games are readable by whoever can read the host's data folder | [games](../reference/games.md) |
| Announces | Signed; need a proof-of-work stamp (about 0.3 s on an nRF52840) | Limits fake identities to a few per second per device; it does not stop a well-resourced attacker | [4.3](../protocol-spec.md#43-proof-of-work-stamps) |
| Path requests, key requests, mail syncs, deposits | Smaller stamp (8 bits) | Cheap for one message, costly for a flooder; a determined attacker can still use airtime | [4.3](../protocol-spec.md#43-proof-of-work-stamps) |
| Files | Encrypted chunks with a random per-file key inside the encrypted offer; the host checks size, digest and chunk geometry; at most 32 active incoming files, 8 per sender | Host receive limits are built in | [6.5](../protocol-spec.md#65-file-chunks) |
| Alerts and bulletins | Signed by issuer keys; receivers trust only configured roots and keys | Trust is whoever holds the root key | [6.6](../protocol-spec.md#66-signed-bulletins) |
| Firmware updates | Ed25519-signed manifest; a node installs only for its own board, a newer version, and a signature matching its built-in release key; OTA is disabled with a missing, weak or development key | Whoever holds the release private key. **Back it up and protect it**: without it field nodes cannot be updated | [6.7](../protocol-spec.md#67-firmware-update-signing) |
| Releases | `SHA256SUMS` signed with the release key | Same key | [6.7](../protocol-spec.md#67-firmware-update-signing) |
| Recovery phrase | BIP39 24 words; the node identity **is** the master identity | Anyone with the phrase is you; it is not stored by the project | [6.8](../protocol-spec.md#68-recovery-phrase) |
| Web client and API on a host | The credential-free path requires the request authority to match the real listener (loopback or its numeric IP) and a same-origin browser request; others need an access key: the shared emergency key or a key of their own from pairing (one-time six-digit code, two minutes, five tries; only a hash kept; a device can be removed alone, [ADR 0017](../decisions/0017-each-device-gets-its-own-key.md)); the host announces its name and port with mDNS, which lets nobody in; header size, time and connection limits; `--require-key` for phones and shared computers | Put a reverse proxy in front for public access and require the key; query-string keys are disabled by default | [GUIDE](../GUIDE.md#public-web-access-with-caddy-and-lets-encrypt) |
| Sharing the Android app | Off by default. While switched on in the web client (30 minutes at most, off when the page is left) a listener of its own serves one file at `/share/app/<128-bit random token>.apk` without the access key; nothing else is reachable there, the file is chosen by the host and never from the request, and each download is logged. The phone side checks that the signing certificate matches before it updates an existing app (Android does this itself) | Anyone on the local network who gets the link while sharing is on can download the app (it is public software). A person must compare the on-screen fingerprint to be sure the file is genuine | [share-app.md](../reference/share-app.md) |
| Server admin | Password stored as a hash, sessions stored as hashes, lockout after 5 failures for 15 minutes; changing the password revokes sessions | The dashboard is plain HTTP unless you put HTTPS in front | audit item 2 |
| Backbone links | Per-IP and per-link rate limits, bans, block lists, a limit of 4 DHT contacts per network | A single operator with many networks is not stopped | [GUIDE](../GUIDE.md#dedicated-server-maarse-server) |
| Moved nodes in the DHT | A host drops its own radio path to a node only for another gateway's record with a valid gateway proof (or a configured endpoint) and an announce signed by the node that is more than an hour newer than the one heard on radio | Any identity can sign a gateway record, so someone holding such an announce can make the host drop the radio path until it hears the node again | [8.3](../protocol-spec.md#83-dht-purpose-and-records) |
| Page server | Regular files up to 2 MiB; links, special files and reparse points excluded; image size limited | The operator must protect the data directory against concurrent local changes | audit item 3 |
| History on hosts | Optional (`--no-history`) | **Stored unencrypted** in `<data>/history` by default (kept 90 days) | [settings reference](../reference/settings.md) |

## Metadata: what is visible

- **On the air:** the destination address of every packet, the path of repeaters
  (as short IDs), packet type, size and timing. The sender is never in the header.
  Anyone with a LoRa receiver in range sees this.
- **Announces:** a node's public keys, its role, and, if the user opted in,
  position and telemetry (position is off by default and rounded to a grid when
  shared).
- **On the backbone and in the DHT:** which hosts hold which addresses, and
  traffic between hosts.
- **Public telemetry** (opt-in by the operator): packet counts and observations
  (observer, time, type, hops, SNR) and, for packets that carry one, the path of
  repeaters as short IDs ([decision 0015](../decisions/0015-public-packet-paths.md));
  message contents stay encrypted.
- **War driving** (since 0.9.15): a contributor
  publishes positions with date, signal, radio settings and equipment. The server's
  published data has no time of day, contributor, point or trip, and positions are
  rounded to about 10 m; others see a point an hour after the upload, the sender at
  once; a person is warned before every trip.

- **The traffic journal on every host** (working copy, [decision 0016](../decisions/0016-every-host-records-traffic.md)):
  every host keeps `traffic.jsonl` in its data folder (at most 16 MB) with every packet it sent and received: addresses,
  names, channel names, link names with peer IP addresses, sizes, times and the reasons for its choices, no message
  text and no keys. The client API serves it under its usual rule (the local browser, or the access key; the phone always
  needs the key); a server serves it after the dashboard login. Anyone who can read the data folder or use the
  client API learns whom this host talked to and when.

Må:rse gives **no anonymity**: it protects content and hides the sender inside a
message, not the fact that two nodes are communicating.

- **Scan** (since 0.9.15): anyone in radio range can ask, without identifying itself, and learns which repeaters,
  anchors and relays are in reach, their addresses, how well it hears them and how well they hear it. The nodes
  already sent most of this unasked; the last item is new. Answers are not authenticated, like hellos: a forged
  answer can claim a node is in reach. War driving publishes both signals for repeaters and anchors that are not
  persons. A scan goes by radio only. War driving asks under a random name kept for one trip, so a listener cannot
  follow the radio's address from scan to scan; the radio's announces, hellos and key requests still show it, and
  the trip's scans can be linked to each other by the shared name.

## Known weaknesses and open items

1. Cryptography not externally reviewed; ratchet is a draft.
2. Channel sender unauthenticated ([decision 0008](../decisions/0008-channel-sender-signing-later.md)).
3. Host history is unencrypted on disk by default.
4. The local-only trust on loopback means any local program can reach a host that
   does not use `--require-key`.
5. A compromised release key would let an attacker sign firmware for every node
   that trusts it. A new key means visiting every node.
6. A replayed old init that a node has forgotten can replace a
   forward-secrecy session, which starts again at the weaker first-message level.
   In released versions a forged packet can do the same.
7. No closed networks ([decision 0005](../decisions/0005-network-key-maybe.md)): any
   node can route through any repeater.
8. Dependency review of 2026-11-20 found no advisories classified as vulnerabilities,
   one unmaintained-package warning (`paste`, transitive) and nine informational
   soundness warnings (`heapless`).
9. War driving uploads are open to anyone: invented points cannot be
   prevented, only checked, limited and removed by contributor.
10. War driving uploads have no point limit (a deliberate choice for now), so one
    sender can fill the storage and block everyone. The storage setting stops the
    disk from filling; there is no bulk removal yet.
11. The war driving key shows all of its owner's points, with times, to whoever has
    it, for example when it is pasted into a web page.
12. Behind a reverse proxy, the limits per client address work only with the trusted
    proxy set and a proxy that appends `X-Forwarded-For`.

13. Scan answers cost airtime on request. Each node limits itself (one answer in 5 s, 30 saved up, one more
    every 15 s: at most about 19 % of a 10 % duty budget over time), but somebody who keeps asking can use up the
    saved answers, after which others in range get none, and a war driver records silence there.

## How this page is kept honest

When a change touches security guarantees, update this page and the specification
in the same change ([AGENTS.md](../../AGENTS.md)): describe the protection and the
remaining boundary, and distinguish released behavior from the working copy,
simulation and physical tests.
