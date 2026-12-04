# How to see the traffic (Traffic and debugging)

> **Type:** how-to · **Status:** working copy (not released). Host, PC web client and Android app built and
> unit-tested; not yet tried with real radios on a phone. Fields of the events: [Traffic log reference](../reference/traffic-log.md).

Every Må:rse host (the phone as node, the PC program, a server) records every packet it sends and receives, which
link it used and **why**, its route searches and DHT lookups, and what it is waiting for. **Traffic and debugging**
shows it. The recording runs all the time; the switch only shows it.

## Turn it on

- **PC web client:** Settings > **Traffic and debugging** > switch **Show traffic** on. The page needs maarse-host
  (the button is grey when the web client talks to a radio over USB or Bluetooth without a host).
- **Android app:** Settings (the avatar) > Experimental > **Traffic and debugging** > **Show traffic**. The page
  needs a host: the phone as node, or your home computer (remote mode).

With it on, your own messages get a way to their journey: a **Route** button under the message on the PC, and
**Show the route** when you press and hold the message on the phone.

## Read it

**Live** lists the newest events first. Each line has the time, what kind of event it is, a short description, the
link (for example `modem 127.0.0.1:47081`, the WisMesh Tag through the phone, or `tcp out nj01...`, the backbone),
and under it the reason. Tap a line for all its fields and **Show the journey**.

| Kind | What it means |
| --- | --- |
| In | A packet arrived on a link (type, hops, SNR, to whom). |
| Result | What the router did with it: for us, passed on, duplicate, invalid, or nothing to do and why. |
| Out | A packet went out: on which links, which links were left out and why, and the reason for the choice. |
| Sent by me | You sent a message: to whom, and how the recipient was reached at that moment. |
| Acknowledged | The recipient's acknowledgement: after how long and over which link. |
| Router | Route search started, route learned, a flood planned with its wait, a flood cancelled. |
| DHT | A lookup started, found or found nothing (with its time), or was not repeated and why. |
| Remote radio | A command to a radio you administer (status, neighbours, ...) and its reply, with the time. |

**How a way is chosen** (also shown on the page): a packet goes out on every link at the same time, radio and
internet, unless the route to the recipient is known; then only on the link of the next hop. A route search goes out
on every link at once, and the DHT is asked at the same time; the first answer decides the route. A resend of a
routed packet goes on every link again. A route search that comes over the internet for a node that was not heard
on this host's radio stays off the air the first time (bordercast).

**The journey** of one message lines up: *Sent by me* with how the recipient was reached, the route search and DHT
lookup if there was no route, each *Out* with its links and reason, and the *Acknowledged* line with the time. A
channel message has no acknowledgement; it is a flood that every repeater passes on.

**Links and contacts** shows the links that are up with their packet counts, and for every contact how it is
reached right now: route with hops, link and when it was last confirmed, or last heard on a link, or found in the
DHT, or not heard yet.

**Waiting for** shows messages waiting for an acknowledgement or for a route, route searches with their next try,
DHT lookups on their way, commands to remote radios waiting for a reply, and the counters of your own radios (send
queue, airtime used, how often the radio waited for a busy channel or for its airtime budget). Those counters come
from the radio every 10 seconds; the state of each single packet inside the radio is not reported yet (it needs a
firmware change, phase 2 of the [plan](../maybe/traffic-transparency-plan.md)).

## Save the log

**Save log** downloads everything the host kept (`traffic.jsonl`, up to two files of 8 MB, oldest first): one JSON
object per line, with the same fields as on the page. On the phone it opens the share sheet. The file holds no
message text and no keys, but it does hold addresses, names, link names and times: share it only with someone you
want to see that.

## Limits

- The view shows what **this host** did. What a repeater far away did is only visible when it reports back; the
  page says so rather than guessing.
- The page keeps the latest 3000 events; the host keeps 5000 in memory and the journal on disk.
- On a busy server the 16 MB journal covers less time than on a phone.
