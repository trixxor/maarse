# Post offices and carry

> **Type:** explanation · **Reader:** someone who wants to know what happens when the recipient is not reachable · **Status:** host post office `tested (automated)` on one computer (`tools/e2e_test.py`, `tools/post_office_test.py`); LoRa trunks and carry `simulated`. Exact rules: [protocol-spec.md, sections 5.10 and 8](../protocol-spec.md#510-store-carry-forward-and-the-delivered-notice).

## The problem

Nobody needs to be online at the same time as the person they write to. A phone
may be off, out of range, or asleep. A mesh that only delivers to nodes that are
reachable right now loses those messages.

## Two mechanisms

**Post offices (store and wait).** A host with a disk keeps mail for others.
When a direct message gets no end-to-end acknowledgement within 45 seconds, the
sender hands it to its own home post office. A radio node goes on sending the
message directly, and shows it as sent, until the post office acknowledges it
(since 0.9.15; earlier releases stop at once, so an
unanswered handover lost the message). The post office keeps it until the
recipient shows up and asks for it. Hosts say that they keep mail in their hellos
and announces; every node picks the best post office among its neighbors as its
"home". Radio nodes keep no mail today: repeaters carry it but 8 KB of flash holds
only 30-40 messages for everyone in range.

A phone or computer is itself the node. It keeps a copy and delivers it when the
recipient turns up, but that copy is lost to the recipient as long as the device
is off. From 0.9.23 it therefore says *Waiting in a
post office* only when another host has confirmed a copy (a `maarse-server`, which
stays on, counts its own); until then it says *Not delivered yet* and keeps
trying, also after a restart. Copies are handed over by internet only: a phone or
computer with just a radio keeps the message itself.

Post offices deliver to a recipient they hear. One that does not hear it (no link
to where it is now) delivers only when asked, so phones and computers also ask for
their mail: replica hosts over the internet, nearby post offices by radio
(`MailSync`, rate limited). `tools/offline_delivery_test.py` tests both with two
or three hosts on one computer; the radio side is only tested with unit tests.

A sender that finds the recipient itself after the post office has taken the
message also sends it once, with the post office's own bytes, so it is shown
only once (from 0.9.23).

**Carry (store, carry, forward).** When there is no route at all, a relay that
holds the message may carry it physically: a hiker's relay hands copies to
people it meets, and a copy that reaches the destination is delivered as an
ordinary message. This is "binary spray and wait": a limited number of copies
(4 for relays), a lifetime of 2 hours, at most 32 carried messages (16 on the
Heltec), kept in RAM only, so a restart loses them. After the
2 hours the carrier gives the message up (releases up to 0.9.14 could start the time anew). If the
application sends the same message again while it is carried, the 2 hours
start from that send.

The **delivered notice** closes the loop: when the destination gets a carried
copy it sends a short 18-byte notice, and carriers that hear it delete their
copies. When it reaches the sender, the app can show "delivered".

## Why this design

- Reuses the same acknowledgements and priorities as normal messages.
- The post office stores messages sealed without a session, because a ratchet
  message delivered days later may fall outside the skipped-key window (see
  [Identity and keys](identity-and-keys.md)). Since 0.9.13 the seal uses the
  recipient's weekly mail key, which the recipient erases after about three
  weeks, so older mail stays closed even if the long-term key leaks later. It is the static seal, without forward secrecy,
  when the sender has no recent key (not written to each other this week, an
  older version, or a radio that does not know the time).
- Messages stay end-to-end encrypted in every post office and every carrier.

## Limits you should know

| Limit | Value | Where |
| --- | --- | --- |
| Time before handing to a post office | 45 s | `DEPOSIT_AFTER_MS` |
| Carry lifetime | 2 h, 32 messages (16 on ESP32-S3), RAM only | `CARRY_TTL_MS`, `CARRY_MAX` |
| Mail quota on a host | 200 MB by default, configurable | `--mail-quota-mb` ([settings](../reference/settings.md)) |
| Radio nodes keeping mail | none (class 0) | [spec 8.1](../protocol-spec.md#81-post-offices-deposit-mailsync) |

## Not done (yet)

- Regional routing with custody transfer between anchors and a home mailbox for
  long LoRa-only distances: parked, see
  [decision 0006](../decisions/0006-long-range-routing-parked.md).
- Delivering MeshCore chats over the Må:rse message loop for LoRa-only phones:
  parked, see [decision 0007](../decisions/0007-meshcore-over-lora-parked.md).

User view of the same feature: [Post offices: messages that wait for you](../user/post-office.md).
