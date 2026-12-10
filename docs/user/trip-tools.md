# "Are you OK?" and "A message's journey"

> **Not released yet.** These two tools are in the working copy only. They
> have been tested with unit tests and a pretend radio in a browser, **not
> with real radios and not on a real phone**.

You find them in **Settings > Experimental**, in the Android app and in the
web client. If you do not see **Experimental**, switch the settings view to
**Advanced**. Both only send ordinary messages and test packets; the radios
need no new firmware.

## Are you OK?

For when you go out alone. A person you choose gets an alarm if you stop
answering.

**This is not an emergency service.** It only works while your phone (or
computer) is on and can send a message. In danger, call the emergency number
(112 in Europe).

1. Pick the person.
2. Pick how often you want to be asked: every 15 minutes, 30 minutes, 1, 2 or
   4 hours.
3. Press **Start**. The person gets a message that it is on.
4. When the time is up, your phone warns you loudly. Press **I am OK**. You can
   also press **I am OK** at any time before that; the clock starts again.
5. When you are home, press **End the trip**. The person gets a message that
   you are fine.

If you do not answer within 5 minutes of the warning, the person gets an
**ALARM** message with the time you last answered and your last known position
with its time. If nothing confirms that it arrived, it is sent again, three
times in all. If there is no connection, it waits and goes out when there is
one. If you press **I am OK** after an alarm, the person is told to ignore it.

The person gets ordinary messages. Their phone does not ring in a special way,
so agree with them beforehand what they should do.

### On the Android phone

It keeps working with the screen off and with another app in front. The page
shows a button for each of these if it is missing:

- **Notifications** must be on, or the phone cannot warn you. A trip cannot be
  started without them.
- **Battery saving** can stop apps in the background. Let Må:rse run.
- **Alarms on the minute** (Android 12 and newer): without it the warning can
  be some minutes late.

It does **not** work if:

- the phone is off, broken or out of battery;
- Må:rse is force stopped, or a phone maker's battery saver closes it anyway;
- there is no connection to your contact (no radio in reach and no internet).

The warning uses the **alarm volume**. After the phone restarts, open Må:rse
once to be sure that the connection is back.

Your position comes from the radio's own GPS, or from the phone if you let
Må:rse use the phone's position. Indoors, or after Android has restarted the
app in the background, it can be old. The alarm always says how old.

### In the web client

The check runs **in the page itself**. Keep the page open and the computer
awake. A closed page, a sleeping computer or a browser that puts the tab to
sleep stops it, and nothing is sent. For a trip away from the computer, use the
phone. A trip started on one device is not shown on another.

## A message's journey

See which way a message to someone takes right now.

1. Pick the person.
2. Press **Show the way**.

After a few seconds (up to half a minute) you see how many stops there are, a
map, and a list from you to them. Each part says **by radio** with how good the
signal is, or **over the internet**. A stop whose place is not known is in the
list, marked **Position not known**, and is not on the map; the dashed grey line
goes past it.

Switch on **Also send them a short test message they can read** if you want
them to see it too. It is off from the start.

Good to know:

- Each press sends one small test packet. The first look at a contact may also
  search the network once for the way.
- It is the way **now**. The next message can go another way, and mail kept in
  a post office takes another path.
- **No answer** means their node did not reply. It may be off or out of reach.
- A stop is named only when its short number fits exactly one node you know.
- A part is called internet when both directions report exactly +10 dB, the
  fixed value for internet links. A very good radio link can by chance report
  the same and be called internet.
