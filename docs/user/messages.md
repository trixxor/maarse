# Sending a message

Write to someone, and Må:rse finds a way to them: over radio, over the
internet, or both. If they are not reachable right now, the message waits
for them.

<p align="center"><img src="../img/user-journey.svg" alt="A message hops from Anna's phone in Skagen over two radio repeaters to a host, over the internet to another host, over a repeater to Bo's phone in Odense, and shows Delivered" width="860"></p>

## How to do it

| | Android app | Web client (PC) |
|---|---|---|
| 1 | Open **Chats** and tap the pencil, or open a contact under **Contacts** and tap **Message** | Click the person in the list on the left |
| 2 | Type and tap **Send** | Type in *Write a message* and press **Enter** |
| 3 | Watch the line under the message (see below) | The same line under the message |

A message can be up to about 150 characters over radio. Longer text,
pictures and voice go as files.

## What the line under your message means

| You see | What it means | Do you need to do anything? |
|---|---|---|
| Sent, waiting for receipt | It is on its way. | No. |
| <span style="color:#c47f12">◷ Not delivered yet · trying until 14:30</span> | Nobody else has the message so far. Your device (your radio, when the radio is the node) keeps trying for 4 hours. (From 0.9.23.) | Leave it on. |
| <span style="color:#c0392b">⚠ Not delivered</span> | The 4 hours are over and no post office took it. | Send it again later. |
| <span style="color:#2e8b57">✓ Delivered</span> | It reached the other person's device. | No. |
| <span style="color:#2e8b57">✓ Delivered (carried by others)</span> | There was no direct way, so other people's devices carried it there (see [Carrying](../concepts/post-offices-and-carry.md)). | No. |
| <span style="color:#c47f12">✉ Waiting in a post office</span> | The other person is not reachable right now. A post office has the message and hands it over as soon as they are back. | No. It arrives by itself. |
| <span style="color:#c47f12">Waiting — no connection</span> | *Your* phone has no connection (no radio, no internet). It is sent as soon as you are back. | Check your radio or internet. |
| <span style="color:#c0392b">Error: …</span> | It could not be sent, and the text says why. | Read the text; usually try again later. |

**The small mark** beside the time says the same in short, on the phone and on
the computer:

| Mark | Meaning |
|---|---|
| One tick | Sent, not confirmed yet. In a channel: sent. |
| Two ticks | Delivered. |
| Envelope | Waiting in a post office. |
| Clock | Not delivered yet: waiting for a connection, or being sent. |
| ! in a circle | Not delivered. |

Messages in a **channel** go to everyone in it, so nobody sends a receipt.
There you only see *Sent to the channel*.

### Areas in channels

A channel can be kept to an **area**, for example North Jutland. Open the
channel and tap the small button next to its name (it says *Everywhere* or the
area). Choose who gets your messages: everywhere, your own area, Denmark or
another area. Only repeaters in that area pass your messages on; you still
receive messages from everywhere your radio hears.

Messages from others show the area they were sent to in small grey text. When
a channel has messages from more than one area, buttons above the messages let
you show only one area (*All*, an area, *No area* or *Other area*). This works
the same for MeshCore channels.

If you send many messages quickly from a radio, it sends them one at a time,
so the later ones can take a while to arrive. If it cannot keep any more, the
message is marked *Error: The queue is full* (web client: *Not delivered: The
queue is full*): wait a moment and send it again.
(Applies to radio firmware 0.9.15 and later.)

## Files from people you have not named

A picture, voice message or file from a contact you have named or confirmed, or
from your own devices, arrives by itself. From anyone else you are asked first:
**Accept** or **Decline**. Nothing is sent over the air until you accept, so a
stranger cannot use your airtime. Text messages always arrive. The question
waits for 10 minutes.

## How did it travel?

Tap or click a message to see what is known about it:

- **A message to you:** whether it came over radio, over the internet, from a
  post office or was carried by another radio; over radio also the repeaters on
  the way and the signal strength of the last stretch.
- **A message from you:** the route, how long it took to be confirmed and how
  many times it was sent.
- **MeshCore:** whether it spread through the whole network or followed a known
  route, the repeaters it passed, and for your own channel messages which
  repeaters passed it on.

A repeater is named if your node knows it; "maybe" means more than one fits.
Messages received before this was added show nothing extra.

## When the other person is away

Phones run out of battery, people go out of range, and sometimes a radio
link is down. Må:rse does not give up:

<p align="center"><img src="../img/user-post-office.svg" alt="Timeline: Anna sends, after 45 seconds without a receipt the message goes to a post office, where it waits up to 7 days until Bo is back and it is delivered" width="860"></p>

**Example.** Anna in Skagen writes to Bo, who is on a boat without
coverage. After 45 seconds without a receipt, her phone sends the message to a
post office. When the post office confirms it, her phone shows *✉ Waiting in a
post office*, and she can turn it off. Until then it says *Not delivered yet · trying until* a time four hours after you sent it: the message is sent again 5, 10 and 30 minutes and 1, 2 and 4 hours after the first time, and as soon as Bo is heard. Two days later Bo comes back into range, his phone asks "is there mail
for me?", and the message arrives. Anna's phone then shows *✓ Delivered*.

Good to know:

- A post office keeps messages for **7 days**.
- A host can keep copies in up to three replica positions. Availability,
  quota and successful storage determine how many copies actually exist.
- If your phone's connection to its radio drops for a while (Bluetooth out
  of range, say), the radio does not pretend it delivered messages to you.
  They wait at the post office, and you get them when your phone reconnects.

## How does it find the way?

You do not need to know this to use Må:rse, but it explains why it works
well even with many users:

1. **The first message looks for a route.** It asks the network "who can
   reach Bo?", and the best way is remembered.
2. **The next messages follow that route.** Only the devices on the way
   send, so the radio stays free for everyone else.
3. **Every step is checked.** If a message is lost between two repeaters,
   only that step is repeated, not the whole way from Anna.
4. **Radio and internet are one network.** Where a host has internet, the
   message can jump across the country in a moment, then continue by radio.

## Try it

The [Denmark simulator](https://trixxor.github.io/maarse/denmark/) shows
all of this on a map of Denmark, running Må:rse's real routing code:

- **Send › Send and follow**: pick two towns and watch a message travel.
- Preset **[Bornholm on its own](https://trixxor.github.io/maarse/denmark/#bornholm_alone)**:
  Bornholm is cut off; a message from Copenhagen waits at a post office
  and arrives when the island is connected again.
- Preset **[Post office dies, a copy delivers](https://trixxor.github.io/maarse/denmark/#office_failure)**:
  one of the three copies still gets through.

## Limits

- Over radio a message is short (about 150 characters).
- If no other post office can be reached and nobody carries it, the message
  waits on Anna's phone or computer instead, and that must stay on.
- *Delivered* means it reached Bo's device. Whether Bo has read it is not
  shown.

---
Related: [For the curious: the protocol](../protocol-spec.md)
