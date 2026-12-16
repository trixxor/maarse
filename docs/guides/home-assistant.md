# How to get my Må:rse sensors into Home Assistant

> **Type:** how-to guide · For a Home Assistant (HA) on a VM, a Raspberry Pi or a mini PC, x86-64 or arm64.
> **Status:** the sensor publishing over MQTT is built and unit-tested against a mock broker. The add-on starts on a
> real Home Assistant (checked 2026-12-15). The side menu entry, the broker options and the rest of this guide are
>  Expect to report what does not match.

## What you get

Every Må:rse sensor your account owns becomes a **device** in Home Assistant, with one entity per measured value
(temperature, humidity, voltage, a pin ...), an **Alarm** entity that turns on while an alarm is raised, and **Last
heard**. Names are the ones you gave the sensor in Må:rse.

A sensor that has a relay also gets a **switch** (see "Switches" below). Not in this version: sending a message from Home Assistant to a sensor.

## What you need

- Home Assistant OS or Supervised (add-ons exist only there). With Home Assistant Container or Core, run
  `maarse-host` yourself and follow [Without the add-on](#without-the-add-on).
- The **Mosquitto broker** add-on (or any MQTT broker) with the **MQTT** integration set up in HA.
- A way for Må:rse to hear the sensors, any of:
  - **Internet only.** The sensor keeps its history on a server (a post office such as nj01), see
    [Sensors](../sensors.md). Home Assistant gets new values within about five minutes. No radio needed.
  - **A Wi-Fi modem** on your network.
  - **A USB radio.** If HA runs in a VM, pass the USB device through to the VM first.
- An account on your other Må:rse device (phone or PC).

## Install

1. In Home Assistant: **Settings › Add-ons › Add-on store › ⋮ › Repositories**. Add
   `https://github.com/trixxor/maarse`.
2. Open **Må:rse** in the store, **Install**, then **Start**. Turn on **Start on boot** and **Watchdog**.
3. Open the add-on's **Log** tab. It says which MQTT broker it found and prints an **access key**.
4. Open **Må:rse** in the side menu of Home Assistant (turn on **Show in sidebar** on the add-on's page if it is
   not there). It needs no access key: Home Assistant has already asked you to log in. The same web client is on
   port 8765 (**Open web UI**), for example from a phone, and that one asks for the access key from the log.

The Mosquitto add-on is found by itself. With a broker of your own (another machine, another add-on), fill in
`mqtt_broker` (`host:port`, not `localhost`), `mqtt_user` and `mqtt_password` in the add-on's **Configuration** tab
and restart it. The log then says which broker it uses.

## Switches (relays)

A sensor with a relay shows up in Home Assistant with a **switch** and a number,
**switch off again after** (seconds, 0 = stays on until switched off):

- The switch shows what the **sensor reported**, not what you clicked. After you
  click it keeps its old state until the sensor has heard the command and
  reported back. A sensor that sleeps hears it when it wakes up (within one
  reading interval); a switch-on that has waited more than three intervals is
  dropped, so it never switches on late.
- If you have not set the number, the sensor's own time counts (60 seconds
  unless you changed it in the designer). The sensor's **longest time** always
  rules, and the number cannot be set above it.
- The XIAO nRF52840 and the Heltec V4 can switch. See "Relays and other outputs" in
  [Sensors](../sensors.md).

## Link it to your account

The add-on is a Må:rse host. It must be part of your account to read your sensors.

1. In the add-on's web client: **Account and devices › Link this device to my account**. It shows an address.
2. On your main device (PC or phone): **Account and devices › Link a device**. Paste the address and press **Link**.

> **Know what this means:** Home Assistant's host becomes one of your devices. It can read your messages like your
> phone can, and it holds your account's keys. Keep Home Assistant as safe as your phone. A separate identity that
> only reads sensors is planned, not built.

## Make the sensors reach it

- With a **server**: on your main device open the sensor and turn on **Keep the history on a server**. Do the same
  for the linked device if it does not follow. Values arrive about every five minutes; alarms with the next fetch.
- With a **radio on the add-on**: in the add-on's **Configuration** tab set `radio_serial` (for example
  `/dev/ttyACM0`) or `radio_wifi` (`host:port` of the modem), save and restart. The sensor sends to its owners'
  devices, and this is one of them.

## Check

In HA: **Settings › Devices & services › MQTT**. Your sensor is listed as a device. A new sensor appears the first
time it is heard. If nothing shows up, watch the topics in the MQTT integration (**Configure**, listen to
`maarse/#`): `maarse/status` must say `online`.

## Updates

Home Assistant shows **Update** on the add-on when a new version is published. Updating keeps your account,
sensors and settings (they are in the add-on's data folder and in HA's backups). Radio firmware is updated from the
web client's own page, as on a PC. Turn on automatic updates for the add-on in HA only if you want Må:rse to change
without you; the default is manual.

## Without the add-on

Run `maarse-host` anywhere on your network (the PC client, a Linux box, the server package) and set
**Settings › MQTT / Home Assistant › Broker** to your broker's `host:port`. The same devices appear. Topics:

| Topic | Content |
|---|---|
| `maarse/sensor/<address>/state` | all values, alarm state, when it was last heard (retained) |
| `maarse/sensor/<address>/alarm` | an alarm raised or cleared (an event) |
| `maarse/status` | `online` / `offline` |

## Problems

- **The side menu entry or Open web UI shows nothing:** the access key is in the Log tab; the port is 8765 by default.
- **No sensor device in HA:** the host must have heard the sensor and have its setup. Open the sensor in the web
  client first; if it is there, MQTT is the problem, not Må:rse.
- **The USB radio is not in the list:** with a VM, pass the USB device through to the VM; then it is in the add-on's
  hardware list.
- **GitHub says the add-on image cannot be pulled:** the maintainer must make the packages
  `maarse-addon-amd64` and `maarse-addon-aarch64` public after the first build.
