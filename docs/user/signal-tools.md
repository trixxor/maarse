# Signal tools: aim an antenna, walk the range, find a lost radio

> **Not released yet.** These three tools are in the working copy only. They
> have been tested with unit tests and a pretend radio in a browser, **not
> with real radios**.

You find them in **Settings > Experimental**, in the Android app and in the
web client. If you do not see **Experimental**, switch the settings view to
**Advanced**.

All three send small questions over LoRa only while the tool is running, about
one every 10 to 15 seconds. Leaving the page stops them.

## Antenna aiming

Use it when you mount or turn an antenna.

1. Press **Find repeaters** and pick the one the antenna should point at.
2. Turn the antenna a little, then wait for the next number (about 10 seconds).
3. Stop where the number is highest. **Best so far** helps you find it again.

The big number is the weaker of the two directions: **I hear it** and **It
hears me**. Switch on **Beep** if you cannot see the screen: faster means
better.

It stops by itself after 10 minutes.

## Range walk

Use it to see where a repeater can be reached. It needs a radio you take with
you, and a position from the phone's GPS or the radio's.

1. Choose a repeater and press **Start walk**.
2. Walk or drive. A dot is added at most every 15 seconds, and only when you
   have moved 30 metres.
3. Press **Stop walk**, then **Save walk** or **Export file** (a CSV table).

| Dot | Meaning |
|---|---|
| Green | The repeater answered and both directions had some margin. |
| Yellow | It was reached, but only just. |
| Red | No answer here. One lost packet is enough for a red dot, so do not trust a single one. |

A computer usually cannot tell precisely where it is. Use a radio with GPS, or
do the walk with the app on your phone. The walk stops after 2 hours, and also
when you leave the page.

## Fox hunt

Use it to find a hidden or lost radio. The radio must be switched on, it must
have been heard before, and you must get close enough to reach it directly.

1. Choose the radio and press **Start hunting**.
2. Walk a little, stop and wait for the next number.
3. **Warmer** means the signal got stronger, **Colder** that it got weaker.

Signals bounce off walls and hills, so go by the trend over several readings,
not by one.

## Limits

- Only radios in **direct reach** can be measured. Nothing is measured through
  another radio.
- Antenna aiming and range walk work with **repeaters**, because only they
  answer a scan.
- Fox hunt with a radio that is not a repeater first sends one search through
  the network, like a first message does. If Må:rse already knows a way to that
  radio **through** another radio, the tool says **Not in direct reach**. When
  the radio itself is the node it may keep using that way even after you have
  come close; try again later.
- Very close to a radio that is not a repeater the meter stays near the top,
  because the answer carries no signal strength, only signal quality.
- When you are connected to a computer somewhere else, antenna aiming measures
  **that** computer's radio, and range walk is not available.
- War driving uses the radio the same way, so stop it first.
