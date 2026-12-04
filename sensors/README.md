# Sensor catalogue

The list of sensors and boards that the sensor designer offers (web client and
Android app). It is data, not code: adding a sensor needs no new app and, for
an I2C chip, no new firmware.

```text
sensors/boards.json        the boards (pins, I2C pins, analogue pins, wake pins)
sensors/catalog/<id>.json  one sensor per file; the file name is the id
sensors/kinds.json         the kinds of measurement: key, number, name, unit and scale
sensors/templates/<id>.json  the starting points (title, one sentence, a first setup)
sensors/catalog.json       everything merged by `python tools/sensor_catalog.py build`
```

**How it gets to people.** The host embeds `sensors/catalog.json`, so it works
offline. When the sensor files change on `main`, `.github/workflows/sensors.yml`
tests them, signs the merged file with the release key and publishes it on the
`sensors` release. A host checks that release about once a day (Settings > Sensor
list, and `GET/POST /api/sensors/catalog/update`), accepts it only if the signature
matches the release key built into it and its version is newer, and keeps it in
its data folder. The clients ask the host, so they show it at once.

## XIAO nRF52840: switched off for now

> Before switching sensors back on, read
> [docs/maybe/sensors-minimal-firmware.md](../docs/maybe/sensors-minimal-firmware.md):
> the plan is to bring them back in a much smaller form, not as they were.

Since 2026-11-30 the XIAO nRF52840 firmware is built without sensor setups: its
flash was nearly full (about 0.5 KB free with update signing; about 29 KB free
without sensors). It keeps what is built in:

- battery voltage and percent, and whether it is on USB power
- the temperature of its chip (not of the air)

**Taken out**, with the approximate flash each part used:

| Part | What a person loses | Flash |
| --- | --- | --- |
| Node: setups, owners, reports, alarms (`firmware/common/src/node/sensor.rs`) | owners, setups over USB and radio, alarms, reports to owners and channels, wake-up mail | 11 KB |
| Setup format and rules (`maarse-core/src/sensor.rs`) | the recipes the designer makes | 5 KB |
| Reading the pins (`firmware/nrf/src/sensor.rs`) | digital inputs and outputs, counters, wake by pin, sleep between readings, BME280/BMP280 | 4.5 KB |
| I2C bus and catalogue chips (`maarse-core/src/sensor/catalog.rs`) | SHT3x, SHT4x, AHT20, BH1750, MCP9808, TMP117, MCP9600, SCD41, ADS1115, ADXL345, MLX90614 and own chips | 2 KB |
| Code shared with other things that changed with it | – | 5.5 KB |

Measured as function sizes of one build; parts share code, so adding one back
costs more or less than its row. A few sensors need the first two rows as soon as
they should send anything to owners; a smaller, fixed report (for example one I2C
chip added to the node's own telemetry) would need much less and is not written.

**To bring it all back:**

1. `firmware/nrf/Cargo.toml`: `board-xiao-nrf52840 = ["sensor"]`.
2. `sensors/boards.json`: `"available": true` for `xiao_nrf52840`, then
   `python tools/sensor_catalog.py build`.
3. The starting points use pin 6, which is also the I2C data pin on this board:
   the designer says so if both are chosen.
4. Build with `MAARSE_RELEASE_PUBKEY` set and check that it still fits.

## Heltec V4 and XIAO ESP32-S3: switched off too

Since 2026-11-30 the ESP32-S3 firmware is built without sensor setups as well, so **no board reads sensors at the
moment**. The designer lists the boards as "sensor firmware coming" and does not make a setup for them. Receiving the
reports and alarms of a sensor node with older firmware still works.

- The Heltec V4 keeps measuring its battery. The XIAO ESP32-S3 has no battery measurement.
- Neither ESP32-S3 board reports a chip temperature (it was never measured there).
- A stored setup stays in flash and does nothing; a node that slept between readings now stays awake.

On the Heltec V4 it frees 6,640 bytes of stack (the "never used" stack after a start went from 3,968 to 10,688 bytes,
measured on one board) and about 62 KB of flash.

**To bring it back:**

1. `firmware/esp/Cargo.toml`: add `"sensor"` to `board-heltec-v4` (and to `board-xiao-esp32s3`).
2. `sensors/boards.json`: `"available": true` for `heltec_v4`, then `python tools/sensor_catalog.py build`, and the same
   in the fallback list `SN_BOARDS` of the web client.
3. Measure the stack on a board (`python tools/stack_probe.py <port>`) after two connections.

## An I2C chip

```json
{
 "id": "sht3x", "name": "SHT30 / SHT31 / SHT35", "group": "Temperature, humidity and pressure",
 "title": "Temperature and humidity",   // what a person asks for, in plain words (shown first)
 "bus": "i2c", "grove": "Grove SHT31, Grove SHT35", "note": "",
 "addrs": [68, 69],            // addresses the chip can have, the usual one first (decimal)
 "measure_ms": 25,             // how long one reading keeps the node awake
 "read": {                     // how to make the chip answer
   "init": [],                 // set-up commands, hex, each 1 to 4 bytes, sent every cycle
   "trigger": "2400",          // hex bytes that start a measurement
   "wait_ms": 20,              // wait after the trigger (at most 10000)
   "ptr": "",                  // register or command written before the read
   "read_len": 6,              // bytes to read (1 to 16)
   "crc": true                 // a Sensirion CRC-8 byte after every two bytes
 },
 "channels": [                 // what the chip measures
   {"name": "Temperature", "kind": "temperature",
    "field": {"bit_off": 0, "bits": 16, "signed": false, "little": false, "mul": 17500, "div": 65535, "add": -4500}}
   // "read": {...} on a channel replaces the shared read (a chip with one register per value)
 ],
 "tests": [                    // REQUIRED: numbers from the data sheet
   {"channel": 0, "answer": "6666938000a2", "value": 25.0}
 ]
}
```

**Write for ordinary people.** `title` is what the sensor does ("Brightness", "Air
quality (CO2)"), `grove` is the name on the box, `note` is one plain sentence (no
addresses, no milliamperes). Anything a person should not have to understand
(an adapter, "any pin", your own chip) gets `"advanced": true` and is shown only
under "More, for tinkerers". The designer hides addresses, calibration and pins
behind "Details".

`value = raw * mul / div + add`, in the unit of the kind with its scale (`0.01 °C`
for temperature: `2500` is 25.00 °C). The tests are run by `cargo test -p
maarse-host sensors::catalog`: every entry must be a valid description, and every
test must give its value. A pull request without tests from the data sheet is not
merged.

Chips that need a calibration table or a long start-up (the BME280, DHT,
ultrasonic) are not described this way: they have a `"driver"` instead of
`"read"`, and work only on a firmware that has that driver.

## A module on one pin

`"bus"` is `analog`, `digital_in` or `digital_out`. See the existing files
(`reed.json`, `soil_moisture.json`, `relay.json`). Only modules that work at 3.3 V.

## Starting points and kinds of measurement

Both live here too, so a new one needs no new app. A **starting point** is a
title, one plain sentence and the first version of a setup (sources and rules, in
the designer's JSON); `cargo test -p maarse-host sensors::catalog` makes a setup
of every one and compiles it. A **kind** gives a measurement its name, unit and
scale (`2500` with scale `100` is `25.00`). Kinds 1 to 11 are the ones the nodes
have always known; a new kind needs a number from **128 up**, which every firmware
accepts (anything between is refused on the node).
