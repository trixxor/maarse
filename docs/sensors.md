# Sensor nodes

A sensor node is a Må:rse node that reads things (temperature, humidity,
pressure, a pin, a voltage ...), sends them to its **owners**, raises alarms,
and can be changed from far away. The setup is made in a **designer** (PC web
client and Android app) out of small sentences such as "when Temperature is
below 10 °C for 2 readings, send an alarm". The designer turns it into a small
**program** that the node runs by itself, so alarms work even when your phone
or PC is off.

Status of this document: **built and tested with unit tests** (core, firmware
logic, host and both user interfaces). 

Sensors are on for the **XIAO nRF52840**, the **Heltec V4** and the **XIAO
ESP32-S3** (D0 to D7 free, I2C on D4/D5; analogue sensors through an ADS1115),
not for the WisMesh Tag, which has no pins for them.  Since 2026-12-13 the node does much less than
before: it reads bytes, compares numbers and sends; the host does the rest. Not
part of this version: outputs that switch themselves by a rule (a relay is
switched by hand, see "Relays and other outputs"), counting pulses, "changed
by" rules, changing the interval from a rule, and sending to a channel.

## What a person sees

- **Contacts > Sensors** (web client and Android): your sensors with their last
  values, alarms in red, quiet sensors in amber, favourites first.
- **An alarm notifies once** (2026-12-16). Android shows a notification in the *Sensor alarms* channel; the app asks
  for the sensor list on every sensor event and once a minute while connected. The web client shows a browser
  notification when its tab is hidden and notifications are on.
- **In Android Auto** the same notification has the shape of a message, so it appears over whatever is on the car
  screen and can be read aloud; a reply marks the alarm as seen, "mark as read" only removes the notification.
  The Må:rse map has a **Sensors** button that opens a panel beside the map; a sensor there shows its alarm,
  outputs, readings with their age and alarm history. Tried in the Desktop Head Unit.
- **Set up a sensor**: pick a template (frost alarm, door or post box, weather
  station, battery watch, empty), adjust the sentences, watch a simulated day,
  and send it to the node.
- **First setup is over USB from a computer** (Chrome or Edge): the node takes
  your account as its owner and gets the recipe. After that, changes can be
  sent over the radio from the PC or the phone; the node fetches them after
  its next wake-up.
- **Owners are people** (accounts), up to four, equal. Each gets the
  readings and alarms you choose.

### Adding a friend as an owner

Owners are equal and there are at most four. To add a friend:

1. The friend opens the sensors page (web client or Android app) and chooses **Copy my owner code**. The code,
   `maarse-owner:` and a line of letters, holds their public identity and device list. It is not secret.
2. You open your sensor, find **Owners**, paste the code and choose **Add owner**. The sensor takes it over the
   radio (a sleeping sensor when it next wakes up) and puts the friend in a free slot.
3. **Remove** takes an owner out again. The last owner cannot be removed.

An owner can also switch the sensor's relays, change its setup and remove the other owners. A sensor holds each
owner's device list as it was when the owner was added: when somebody links a new device to their account, the
sensor does not hear of it until the list is written again. Choose **Add owner** with that person's new code: a
person who already owns the sensor keeps their slot and gets the newer list. Until then a command from the new
device is refused with "You are not an administrator of this node". An owner goes to the sensor in two radio
pieces (`ADD_OWNER_PIECE`, op 10) because a radio packet is too small for the whole of it; over USB op 6 is used. This is also what happens to Home Assistant when its add-on is linked after the sensor was claimed.


When history on a server is switched on, the sensor sends to the server only, and the first owner's devices read the history from there. A friend added as a second or later owner cannot read that history, so the sensor also sends the readings and alarms directly to owners in slots 2 to 4 (verified on a phone that is only on the internet, 2026-12-15).
## History on a server

A person can keep the readings of **up to five sensors** on a server for
**30 days**, so that every device of theirs can draw the graphs. Switch it on
per sensor (**Keep the history on a server**, in the web client and the Android
app); switch it on on the device that receives the sensor's reports, or on each
of your devices.

- **The server cannot read it.** Each batch is encrypted with a key that only
  your devices have, and stored under a random-looking name. The server sees
  when batches arrive, how large they are and which network node sent them.
- **Which servers:** the post offices that have the feature switched on. On a
  maarse-server the operator sets **Sensor history (MB)** (0, the default, means
  not offered); it is the limit for everyone together.
- At most one reading per value every ten minutes is kept there. Alarms are not.
- A device sends what is new about once an hour and fetches what the others
  sent at the same time.
- **Removing a linked device** gives your devices a new key; the removed one
  cannot read what is stored afterwards. Restoring the account from a backup
  also gives a new key: history that only the server had under the old key is
  then unreadable, and what your devices still have is sent again.

### The sensor writes to the server itself

Built 2026-12-14 and released, tested on one computer. Needs the same new version on the sensor, the
server and the devices.

- When history is switched on, the device registers the sensor at a server and
  leaves it the setup, encrypted. It then tells the sensor where to send.
- The sensor locks each report with a key only the account's devices can work
  out, and sends it to the server. The server cannot open it. A sensor holds no
  key that opens anything.
- Plain readings go at most every ten minutes, alarms at once. A node with a
  server also sends one summary a day (lowest, average, highest). No screen
  shows the summaries yet.
- If the server does not acknowledge within 20 seconds, the report goes to the
  owners' devices as before.
- A server takes reports only from sensors registered with it, at most five per
  account. It acknowledges a report when it receives it, also when it then has
  no room for it.
- Devices fetch every five minutes, so readings show up later than when the
  sensor sent them straight to a device. A server does not yet send alarms on:
  they arrive with the next fetch.
- An ESP32 sensor that sleeps deeply loses the running day, so it gets no daily
  summary.

## In Home Assistant

A host with an MQTT broker set (**Settings › MQTT / Home Assistant**) publishes every sensor it knows as a device with
its values, an alarm and when it was last heard. For Home Assistant OS there is an add-on. See
[How to get my sensors into Home Assistant](guides/home-assistant.md). 

## Relays and other outputs

A sensor can switch something: a relay for a pump, a lamp, a buzzer. It is
switched by a person, not by a rule, from the sensor's card in the web client
or the Android app, or from a switch in Home Assistant. **The XIAO
nRF52840 and the Heltec V4 can do it**; a board without sensor firmware refuses a setup with an output.

Add **Relay** (or Lamp, Buzzer, Pin out) in the designer. Each output has
three settings:

- **Switched on when the pin is High or Low.** Many relay modules switch on a low pin.
- **Switches off again after** (default 60 seconds), or **Stays on until I
  switch it off**. A person can choose another time each time they switch it on.
- **Longest time it may stay on** (default no limit). It is kept by the sensor
  itself and rules over every request, also a "stays on" one, so a lost "off"
  cannot leave a pump running for ever. A sensor with a solar panel can leave it
  at no limit; a pump on a battery should have one.

A sensor has at most two outputs, and an output pin cannot also be an input.
Every output is **off after every start** of the sensor. The state shown is the
one the **sensor reported**, not the one that was asked for: the switch shows
"Switching on …" until a report confirms it.

**Awake or asleep.** A sensor that sleeps hears a command only while it is
awake: a few seconds after each reading (12 seconds when it has an output). The
host keeps what a person wants and sends it again after every report until a
report shows it done, so the switch happens within one reading interval. A
switch-**on** that has waited more than three intervals (at least 2 minutes, at
most an hour) is **dropped**: the sensor could sleep for hours and must not
switch a pump on late. A switch-**off** never expires. A sensor with an output
that is **on** does not go to sleep until it is off again. If the switch must
work at once, untick **Sleep between** (the sensor then needs power).

**Who may switch.** A command is checked like every other command to a sensor:
it must come from an owner of the sensor or an administrator of the node, with
a counter that has not been used. Note that the counter is kept in memory for
this command (as for "read now"): after a restart of the node an old command
inside the 10-minute clock window could be repeated.

## A test build with sweeps

To check the whole chain (node, radio, host, graphs, limits, Home Assistant) against values you know in
advance, build the firmware with the feature `sensor-test` (never part of a release):

```text
cd firmware/esp && cargo +esp build --release --features board-heltec-v4,sensor-test
cd firmware/nrf && cargo build --release --features board-xiao-nrf52840,sensor-test
```

The battery, chip temperature, analogue inputs and digital inputs of a setup then give sweeps of the time
since boot instead of the hardware: battery 3300 to 4200 mV (triangle, 600 s), chip temperature -10 to 40 °C
(triangle, 900 s), analogue 0 to 2400 mV (triangle 600 s, sawtooth 300 s or 8 steps over 480 s, by pin id),
a digital input high for 30 s and low for 30 s. The values are in `firmware/common/src/sensor_test.rs`; two
readings that are a whole period apart must be equal. Relays and I2C sensors are not simulated. A chip that
deep sleeps starts its sweeps again at every wake, so switch **Sleep between** off.

**A Wi-Fi modem does not run its sensor setup.** A board whose Wi-Fi is switched on as a modem for a host
(Settings > Wi-Fi > modem) skips the measuring cycle completely: the recipe is there, but `cycles` stays 0 and
nothing is sent. Switch the modem off on a board that is to measure. USB and Bluetooth modems do keep reading.

## Building blocks of a recipe

| Part | Choices |
|---|---|
| **Inputs** | a sensor from the catalogue (below), a sensor you describe yourself, battery voltage, chip temperature, a digital input pin, an analogue input (Heltec V4 only; elsewhere through an ADS1115) |
| **Outputs** | a relay, lamp or buzzer pin that you switch by hand (XIAO nRF52840, XIAO ESP32-S3 and Heltec V4, at most 2) |
| **When** | every N minutes, a value compared with a limit (for N readings in a row, with a separate "back to normal" level so it does not flap), a pin changes |
| **Then** | send readings, send an alarm (with your own text, at most 40 bytes) |
| **Limits** | at most 8 inputs, 8 rules, 3 steps per rule, 64 bytes of alarm texts together, 256 bytes in all; at least 30 s between cycles |

There are no loops and no free-form code: a recipe cannot hang or damage a
node. The designer shows how much of the 256 bytes is used and how much radio
time a day the setup costs (typically 55 s, 0.06 %).

A pin is normally read once per cycle, so an opening that is shorter than the
cycle is missed. For doors, buttons and mailboxes switch on **Wake the sensor
when this pin changes** for the pin: the pin then wakes the node from sleep
the moment it changes, and a wake by the pin means that something happened.
The designer warns if a pin rule has neither a wake pin nor a short interval.

## Sensor catalogue, Grove modules and your own sensors

The designer's **Add a sensor or pin** list comes from the host
(`GET /api/sensors/catalog`), so the web client and the Android app always
offer the same boards and sensors. A sensor only shows if the chosen board
can run it.

**The catalogue is data, not code.** It lives in the repository's `sensors/`
folder (one JSON file per sensor, `boards.json`; see `sensors/README.md`), is
merged into `sensors/catalog.json` by `tools/sensor_catalog.py build`, and is
embedded in the host. It is not in the apps and not in the firmware:

- **Apps and web client** only draw what the host sends: the sensors, the boards, the
  kinds of measurement with their units, and the starting points. Nothing about a sensor is
  built into them.
- **Nodes** need no update for a new I2C chip: the recipe carries the
  description of how to read it (see below).
- **Hosts update it from GitHub.** When files in `sensors/` change on `main`,
  `.github/workflows/sensors.yml` runs the tests, signs the merged file with the
  release key (the one that signs the firmware and the Windows updates) and
  publishes it on the rolling `sensors` release (a pre-release). A host looks
  there about once a day (switch off or ask now under **Add a sensor or pin >
  Check for updates**, or `POST /api/sensors/catalog/update`). It accepts a list
  only if the signature matches the release key built into it (a build without
  the key never updates), the file matches the signed checksum, every description
  fits together, every test from a data sheet gives its number, and the version is
  newer than the one in use. The accepted files are kept in
  `<data>/sensor-catalog/` and checked again at every start. The Android app has
  no `curl`: it downloads the three files itself and posts them to the host,
  which does the same checks.
- **A catalogue entry that needs a firmware driver** (`"driver"` instead of a
  description, today only the BME280) works only when the firmware has it.
  Other chips never need new firmware.

**Plain words first.** The designer is for ordinary people: the list shows what a
sensor does ("Temperature and humidity", "Brightness") with the name on the box
below it, the chip name only as a hint. Technical choices (I2C address, analogue
adapter, calibration in millivolts, pins, "Build your own") sit behind **Details**
on a sensor and **More, for tinkerers** in the list. When a sensor needs extra
hardware, the designer says so in a sentence (a soil sensor on a board without
analogue input: "plug it into a Grove ADC module, and the module into the sensor
port"). The starting points (frost alarm, room climate, air quality, motion alarm,
mailbox, ...) are the simplest way in.

What is in it now:

- **I2C chips:** BME280/BMP280, SHT30/31/35, SHT40/41/45, AHT20/AHT21/DHT20,
  BH1750 (light), MCP9808, TMP117, MCP9600 (thermocouple), SCD41 (CO2; 5 s awake
  per reading), ADS1115 (four analogue inputs), ADXL345 (motion), MLX90614
  (infrared thermometer). Each entry must carry tests with numbers from the data
  sheet; CI refuses an entry whose test fails.
- **Grove modules on one pin:** PIR, button, touch, reed switch, tilt, vibration,
  flame, Hall, infrared obstacle, and the analogue ones that
  work at 3.3 V (soil moisture, water, light, sound, rotary knob, UV). An analogue
  module can be shown as a level: a **calibration** turns millivolts into a
  percentage (`dry reads 2600 mV = 0 %`, `wet 1200 mV = 100 %`) before the rules
  and reports see the value. Calibrate every module: the numbers in the list are
  only a start.
- **Your own I2C sensor** ("Build your own"): the designer asks for the
  address, the set-up bytes, the start-measurement bytes, the wait, the
  register, how many bytes to read, whether a check byte follows every two
  bytes (Sensirion CRC-8), and which bits are the number and how to scale it.
  It is the same description a catalogue entry has. A description cannot hang or
  damage the node, but the designer cannot try the chip: check the numbers against
  the data sheet.
- **What a new catalogue cannot do:** a sensor that needs a firmware driver (DHT, ultrasonic), a new board,
  or a new *kind of screen* in the designer. A new kind of measurement is fine (id 128 or up).
- **Not supported yet:** DHT11/DHT22 and other single-wire sensors, ultrasonic
  distance, 1-Wire (DS18B20), serial sensors (GPS, particles), VL53L0X, and
  5 V modules such as the MQ gas sensors (the boards give 3.3 V).

## Wake by pin (a mailbox)

A **wake pin** wakes a sleeping node when its value becomes 1. An Edge rule
("when the pin reads 1") then fires at once, whatever the pin looked like at the
last cycle and even after hours of sleep or a restart. The wake cycle takes the
pin as 1 even if the flap has closed again by then. The timer still wakes the
node at its interval (for example once an hour to report the battery).

- **Wiring:** use a *normally open* reed switch that **closes** when the flap
  opens, between the pin and GND. The designer sets the pin to wake on a low
  level, held high by a pull-up. A switch that is closed while nothing happens
  would lose about 70 µA through the pull resistor.
- **nRF52840:** any free pin (D0, D6, D7); the chip wakes on the pin's PORT
  event in System ON.
- **ESP32-S3 (Heltec V4):** only the RTC pins GPIO 3, 4 and 6. The pin is armed
  before deep sleep and the node learns at boot which pin woke it.
- A pin that is still at its wake level when the node goes to sleep (a flap
  that is stuck open) is not armed, because it would wake the node at once,
  every time; the next timer wake looks again.
- A mailbox alarm never clears by itself. Press **Mark as read** on the sensor
  page after you have emptied the box.

## Pins and boards

Only pins that are free on the board are offered.

| Board | Free pins | I2C | Analogue |
|---|---|---|---|
| Seeed XIAO nRF52840 + Wio-SX1262 | D0 (P0.02), D6 (P1.11), D7 (P1.12) | D6 = SDA, D7 = SCL (takes both pins) | none yet (use an ADS1115) |
| Heltec WiFi LoRa 32 V4 | GPIO 3, 4, 6, 38, 39, 40, 41 | GPIO47 = SDA, GPIO48 = SCL (the OLED has its own bus) | GPIO4 (ADC1, 0 - 2.5 V) |
| Seeed XIAO ESP32S3 + Wio-SX1262 | D0 to D7 (GPIO 1 to 6, 43, 44) | D4 = SDA, D5 = SCL | none (use an ADS1115) |
| RAK WisMesh Tag | not a sensor board | – | – |

**RAK WisMesh Tag** (since 0.9.13): the firmware no longer has sensor
setups on the tag, which is a finished product without free pins. It still
reports its built-in measurements (battery voltage, the temperature of its chip,
not of the air, and its GPS position when you share it), and as a phone's radio
it still sets up other sensors over the radio. A sensor command for the tag
itself is answered with "This board has no sensor setups". A tag that had a setup
stops sending sensor messages and alarms after the update.

The radio of the XIAO nRF52840 kit uses D1 to D5 and D8 to D10 (Meshtastic's
`seeed_xiao_nrf52840_kit` variant lists the same pins). That is why only three
pins are free there. The XIAO ESP32S3 kit puts its radio on D8 to D10 and the
connector under the board, which leaves D0 to D7 free.

**Grove Shield for XIAO** (3.3 V on all connectors): connectors 1 to 3 are
D0/D1, D1/D2, D2/D3, connectors 4 and 5 are I2C on D4/D5, connector 6 is UART
on D6/D7, connectors 7 and 8 are D8/D9 and D9/D10. On the nRF kit only
connector 6 can be used (an I2C Grove cable fits it: the wires sit in the same
places), because everything else is on the radio's pins. 

**A repeater with a sensor.** A repeater is powered all the time, so turn off
**Sleep between readings**: the node then forwards packets as usual and the
sensor reports at its interval. 

On the Heltec V4 power a sensor from **Ve** (switched, off while asleep) or
3V3. The ESP32 reads the pin plan (I2C, analogue) at boot, so the node
restarts by itself when a new recipe needs a different plan.

## What each board supports

All three boards with sensors can use every input entry of the catalogue (12 I2C
chips and the analogue and digital Grove modules). Outputs (relay, lamp,
buzzer) are offered on all three. What limits you is pins, not the list.

| | XIAO nRF52840 + Wio-SX1262 | Heltec V4 (ESP32-S3) | XIAO ESP32S3 + Wio-SX1262 |
|---|---|---|---|
| I2C chips | all, on D6/D7 | all, on GPIO47/48 | all, on D4/D5 |
| Digital Grove modules | only **3 free pins** (D0, D6, D7); the I2C bus takes D6 and D7, so **one** pin (D0) is left | 7 free pins | 8 free pins (D0 to D7); the I2C bus takes D4 and D5 |
| Analogue Grove modules | only through an **ADS1115** adapter | 1 direct pin (GPIO4, up to 2.5 V), more through an ADS1115 | only through an **ADS1115** adapter |
| Wake by pin | any free pin | GPIO 3, 4 and 6 only | D0 to D5 |

**Limits on a BME280/BMP280:** they start after the sensor's first reading,
because the chip's calibration is needed to work them out; the host then sends
the setup again by itself. A humidity limit is worked out for 20 °C (about
±3 %). A limit on air pressure is not possible.

 The maths of every chip passes the example numbers from
its data sheet, but compare the first reading with a thermometer (or similar)
before relying on it.

## Sleep

A recipe can let the node sleep between cycles (default on).

- **nRF52840:** the node keeps its RAM and wakes by its own timer. The
  SX1262 goes to sleep, Bluetooth, USB and the 32 MHz crystal stay off. On
  battery with a sleeping recipe the board starts without USB and Bluetooth;
  plug in USB and press reset to talk to it.
- **ESP32-S3:** the chip deep sleeps and the wake restarts the firmware. What
  it must remember (which alarms are active, how many readings in a row were past
  a limit, unsent readings) is kept
  in flash, written only when it changes. A timer wake runs one cycle without
  Bluetooth, Wi-Fi or the display. After a power-up or reset the node stays
  awake for 10 minutes (and while a client is connected), so there is time to
  set it up. The RTC timer keeps the clock through the sleep.
- Between cycles the node does not forward packets. A sensor is a leaf, not a
  repeater.

Wake time is set by the interval (for example 60 minutes for a wake every
hour). Commands for a sleeping node wait at a post office; the node asks for
its mail about once an hour.

## Battery life: a mailbox on one 18650

**An estimate, not a measurement.** The sleep current is the biggest unknown, so three cases are shown. Measure with an ammeter before
promising anything.

The case: a sensor on the XIAO nRF52840 + Wio-SX1262 in sleep mode, one 18650 of
2500 mAh. The flap opens once a day (a wake by the reed switch sends "post in the
mailbox"), and a timer wake every 12 hours sends temperature and battery level.
That is **3 wake-ups a day**. Each wake sends two messages: the reading or alarm
(about 100 bytes, 0.59 s on air at SF9/125 kHz) and the hourly mail check
(about 0.4 s), then stays awake at least 8 s to hear the acknowledgement.

| | Optimistic | Realistic | Pessimistic |
|---|---|---|---|
| Sleep current (whole board) | 10 µA | 30 µA | 100 µA |
| Awake time per wake-up | 8 s at 7 mA | 12 s at 8.5 mA | 40 s at 8.5 mA (no ack) |
| Transmit power, current | 14 dBm, 60 mA | 22 dBm, 118 mA | 22 dBm, 118 mA |
| Resends | none | 20 % | 50 % |
| Energy per wake-up | 32 µAh | 67 µAh | 143 µAh |
| Messages, 3 a day | 0.10 mAh | 0.20 mAh | 0.43 mAh |
| Sleep, 24 h | 0.24 mAh | 0.72 mAh | 2.4 mAh |
| **Node per day** | 0.34 mAh | 0.92 mAh | 2.8 mAh |
| Usable part of the cell | 90 % | 85 % | 75 % (cold) |
| Self-discharge of the cell | 1 %/month | 2 %/month | 3 %/month |
| **Life, node only** | about 18 years | about 6 years | about 1.8 years |
| **Life with self-discharge** | **about 5 years** | **about 2 years** | **about 1 year** |

What this says:

- **The messages hardly matter.** Three wake-ups a day cost 0.1 to 0.4 mAh. Sleep
  current and the cell's own self-discharge (1.7 mAh a day for 2500 mAh at 2 %
  a month) use far more. A good low-self-discharge cell matters more than the
  radio settings.
- **Realistically two years**, with a range from one year to five.
- **Cheap changes that help:** transmit at 14 dBm instead of 22 (roughly halves
  the radio energy, if the range allows it), ask for mail once a day instead of
  at every wake (`MAIL_EVERY` is one hour), and shorten the 8 s wait.
- **The battery divider** on the XIAO is on all the time (the firmware must keep
  it on): about 2 to 3 µA of the sleep current. The battery task wakes every 60 s
  to measure; that is under 1 µA on average.
- **Heltec V4 (ESP32-S3) is different: the table above does not apply to it.** See below.
- A normally-open reed switch that closes when the flap opens costs nothing while
  the flap is shut. A switch that is closed all the time loses about 70 µA.
- Cold lowers the capacity of the cell: a mailbox in a Danish winter loses
  perhaps 10 to 20 % (the pessimistic column).

### The same mailbox on the Heltec V4 (ESP32-S3)

The ESP32 deep sleeps and **restarts the firmware at every wake** (about 2 s at
roughly 40 mA), stays awake about 10 s at about 30 mA (CPU and radio receiving),
and transmits at much higher current: the SX1262 plus the board's power amplifier
(about 220 mA at 22 dBm, from the board profile in `firmware/esp/src/main.rs`).
One wake-up costs about **180 µAh**, against about 67 µAh on the nRF kit
(realistic case), so the messages cost 0.54 mAh a day instead of 0.20.

The real unknown is the **sleep current of the whole board**: one source says
under 20 µA, another measured about 12 mA in deep standby (the OLED, the power
amplifier or the USB chip may stay powered). Same cell (2500 mAh, 85 % usable,
2 % a month self-discharge, 3 wake-ups a day):

| Sleep current of the board | Node per day | Life, node only | Life with self-discharge |
|---|---|---|---|
| 20 µA (the optimistic claim) | 1.0 mAh | about 5.7 years | **about 2 years** |
| 100 µA | 2.9 mAh | about 2 years | about 1.3 years |
| 1 mA | 25 mAh | about 3 months | about 3 months |
| 12 mA (the pessimistic measurement) | 290 mAh | about 1 week | about 1 week |

So the Heltec V4 can reach about the same two years as the nRF kit **only if its
real sleep current is near 20 µA**. Until someone measures it, treat it as
mains- or solar-powered, or expect days to months on a cell. The XIAO nRF52840
kit is the board to use for a battery-only mailbox.

## How it is built

| Part | Where |
|---|---|
| The node's program, limits, reports | `maarse-core/src/sensor/program.rs` |
| Running the steps on a board | `firmware/common/src/sensor_run.rs` |
| Node runtime (cycles, owners, acks, sleep) | `firmware/common/src/node/sensor.rs` |
| Flash sector (program, owners, state) | `firmware/common/src/storage.rs` |
| Board code | `firmware/nrf/src/sensor.rs`, `firmware/esp/src/sensor.rs` |
| Setup to program, report to values | `maarse-host/src/sensors/lower.rs` |
| Host: history, designer help | `maarse-host/src/sensors.rs`, `maarse-host/src/node/sensors.rs` |
| Message formats kept by the host, BME280 maths | `maarse-core/src/sensor.rs` |
| The catalogue (data) | `sensors/`, merged by `tools/sensor_catalog.py` |
| Web client | `maarse-client/index.html` ("sensors" section) |
| Android | `android/.../Sensors.kt`, `ui/SensorsUi.kt` |

### The program, in bytes

```text
version (1) = 2 | flags (1) | interval s (u16) | report_to (1) | alarm_to (1)
| every (1: a report at every n-th wake-up, 0 = only on change)
| steps length (1) | n triggers (1) | steps | triggers | notes
step    = 1 battery (2 bytes, mV) | 2 chip temperature (2 bytes, 0.1 °C)
        | 3 pin, mode (1 byte) | 4 pin, analogue (2 bytes, mV)
        | 5 I2C write: address, n, bytes | 6 wait: ms (u16)
        | 7 I2C read: address, n, first bytes, length (at most 32)
        | 8 output: pin, flags (bit 0: "on" is low), default on-time s (u16),
        |   longest on-time s (u16); 1 byte out: the state it is in (at most 2)
        top bit of the step number: once, for the calibration
trigger = first bit (u16) | bits | signed/little | comparison | limit (i32)
        | back-to-normal (i32) | readings in a row | quiet time (steps of 5 min)
notes   = for the host only: how to turn the bytes into values, rule numbers
          and alarm texts (see `maarse-host/src/sensors/lower.rs`)
```

A program is at most 256 bytes, reads at most 48 bytes a cycle and holds at
most 8 triggers. `report_to` and `alarm_to` are masks of the node's owners.

### Messages (content type `0x0E`)

```text
REPORT (3): seq | program checksum (u16) | age s (u16) | raised | changed
            | failed steps (u16) | the bytes read
CALIB  (4): program checksum (u16) | the bytes of the steps that run once
```

A report carries its age, not a time, so a node without a clock can send it,
and a report that was not acknowledged is sent again. Each owner gets one
message to the device of theirs that was heard most recently. The ack is the
ordinary end-to-end one; mail kept by a post office is acknowledged by a
delivery receipt (see the protocol specification, section 8.1).

Each owner is tracked separately: one who has acknowledged is not sent that
report again. An acknowledgement that arrives after the cycle has ended still
counts, as long as the node has not slept in between (working copy after
0.9.43, tested in software only). A host that already has an alarm stores and
rings it only once, however often it arrives.

A host that does not know the program asks the node for it (`GET_RECIPE`), and
then turns reports into values and alarms. It stores and shows them as
`READINGS` (1) and `ALARM` (2) messages, which is also what its clients see.

### Owners and commands

A node keeps each owner's master public identity and the latest signed device
list. A device in the list is an owner's
device: it may send commands, and the counter against replays is the person's,
shared by all their devices. A newer list sent to the node replaces the old
one, which is also how a lost phone is removed. Owners may add and remove
other owners.

Commands are `Command::Sensor` (companion `0x39`) with an operation byte:
get/write the program (in pieces, checked with a CRC), read now, status, add or
remove an owner, and **switch an output** (`SET_OUTPUT`, op 9:
`output (1) | state (1: 1 on, 0 off) | seconds (u16, optional)`; without seconds
the output's default time counts, 0 seconds means until switched off, and the
output's longest time always rules). The answers are `Event::Sensor` (`0xbd`). A command for
another node goes to it as a control command (so the sender must be an owner).
The host adds its own operations (history, simulation, naming); see
`maarse-core/src/sensor.rs` (`op` and `error`).

**Removing a setup.** *Remove setup from the sensor* (More menu, web client and
Android) writes a recipe of length 0 (`WRITE_RECIPE` with total 0 at offset 0).
The sensor stops measuring and reporting; its owners stay, and the host keeps the
readings. `PUT /api/sensors/setup` with `null` removes the host's copy of the
setup. Over the radio it takes effect when the sensor next wakes up.

### The host's HTTP API (used by both user interfaces)

```text
GET  /api/sensors                      list with last values and alarms
GET  /api/sensors/catalog              boards and sensors the designer offers
GET  /api/sensors/catalog/update       which list is in use, when it was checked
POST /api/sensors/catalog/update       {"check":true}, {"auto":bool} or a signed list {"catalog","sums","sig"}
GET  /api/sensors/series?node=&chan=&from=&to=&max=
GET  /api/sensors/alarms?node=
GET  /api/sensors/setup?node=   PUT    the designer's document
POST /api/sensors/meta                 name, favourite
POST /api/sensors/output               {"node","output","on","seconds"?}: switch an output (sent to the sensor within seconds)
POST /api/sensors/forget
POST /api/sensors/compile              setup -> program, size, checks
POST /api/sensors/decompile            program -> setup
POST /api/sensors/simulate             setup + scenario -> a simulated day
```

The designer works on the setup JSON; the host builds and checks the recipe
and runs the same engine the nodes run, so the test in the designer shows what
the node will do. A host keeps at most 50 sensors and drops a sensor that
sends more than 400 readings an hour.

Two settings in the setup JSON are not part of the recipe:

- `rules[].on`: `false` keeps a rule in the designer but leaves it out of the
  recipe (the sensor never gets it, and it does not count in the limits). A
  missing value means on. A change reaches the sensor when the setup is sent.
- `quiet`: `{"on": true, "min": 120}`, the host's "node went quiet" rule.
  The host lists the sensor as `quiet` (and shows it in amber and under
  Alarms) when it has heard nothing for `min` minutes (5 to 10080). It runs on
  the host, so it needs the host to be running and the setup to be saved on the
  host (sending the setup does that). Without the setting a sensor is quiet
  after two hours, as before. The designer warns when `min` is shorter than
  two reading intervals. There is no push notification yet: the state shows in
  the lists.

A setup can be shared as one line of text, `maarse-sensor:` followed by the
setup JSON in base64url (the channel is left out). A setup opened from such a
link or from a file never keeps its recipients or channel: it starts with you
as the only receiver, so a setup from someone else cannot send your readings
elsewhere. The designer reads the setup of another of your sensors the same
way (the copy of the setup the host saved).

## Limits

- **Relays and sleep.** A node avoids sleep while an output is on. A Heltec V4 output pin is not held in deep
  sleep, so an "off" relay pin floats then, which suits modules with a pull-up or pull-down.
- **Sleep current of the Heltec V4.** The product page says under 20 µA; Heltec's own test measured about 12 mA in
  deep standby. Measure your own board before you rely on a battery life.
- **Claim by Bluetooth or from Android is not built.** The first setup needs
  a computer with USB; Android can change a sensor it already owns.
- **A device list that revokes a lost phone reaches a sleeping node only after
  its next wake-up** and only if the host that manages it sent it; there is no
  push to a node that has never been set up from this host.
