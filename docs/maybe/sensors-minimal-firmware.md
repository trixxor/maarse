# Sensors with the least firmware (idea, to investigate)

Status: **idea, not started.** Written 2026-12-04. To be looked at more closely
when sensors are added to the firmware again. Nothing here is built or decided.

Today no board reads sensors (see [sensors/README.md](../../sensors/README.md)).
Turning the old code back on is **not** the plan: the aim is as many sensors as
possible with as little firmware as possible, and not every sensor is needed.

## What the old code costs

Measured 2026-12-04 on the XIAO nRF52840 (current code, release key, version
0.9.15), built with and without the `sensor` feature:

| Part | Flash |
| --- | --- |
| Cycle, sending, backlog and acknowledgements (`firmware/common/src/node/sensor.rs`) | about 10-11 KB |
| Board part: pins, I2C, wake on pin, sleep (`firmware/nrf/src/sensor.rs`) | about 5.5 KB |
| Reading the recipe (`Recipe::from_bytes` alone) | 3.6 KB |
| Owners (person device lists) | about 1 KB |
| Formatting values as text for channel messages | about 1 KB |
| I2C chip descriptions and the generic reader | about 0.8 KB |
| **Total, including code that grows elsewhere** | **+29.8 KB flash, +2.7 KB RAM** |

The XIAO nRF52840 has 33 KB free without sensors, so the old code would leave
2.9 KB. On the ESP32-S3 flash is plentiful but the stack is not: switching the
sensors off freed 6.6 KB of stack on the Heltec V4.

The per-sensor part is already small, because an I2C chip is data (a JSON file
in `sensors/catalog/`), not code. The cost is the frame around the sensors.

## The idea: the node measures raw numbers, the host does the maths

**The node only does three things:**

1. **Runs a small measuring program** from the setup. The program is a list of
   fixed steps: write bytes on I2C, wait N ms, read N bytes, read a pin, read an
   analogue input, count pulses, measure pulse widths. The result is a few raw
   bytes.
2. **Sends the raw bytes** through the ordinary message path, which already
   keeps a message until the post office has it. No separate sensor backlog.
3. **One simple trigger:** "bytes X to Y above or below a raw number, N times in
   a row", plus wake on a pin. That is enough for alarms.

**The host and the apps do the rest from the catalogue:** formulas, CRC checks,
calibration (for example the BME280 compensation), units, alarm texts and value
maps. When a person sets "alarm above 30 °C", the host turns it into the raw
number the node compares with.

With this, a new sensor costs no firmware, including chips that need a driver
today. **Estimate** (not measured) for the whole sensor part: **about 5-7 KB
instead of 29.8 KB.**

Costs and open points:

- Messages grow by a few bytes, because they carry raw values.
- A receiver needs the catalogue to show values. The host has it (with signed
  updates), and both clients ask the host.
- Raw thresholds work when the raw value rises or falls steadily with the real
  one; check this for every chip that should have alarms.
- The measuring program must fit in the recipe (today at most 256 bytes).

## Choose interfaces, not sensors

When sensors are data, firmware is spent per **kind of connection**. The choice
to make is which interfaces to support. Sizes are estimates.

| Interface | Covers, for example | Firmware, estimate |
| --- | --- | --- |
| Battery and chip temperature | (exists already) | 0 |
| Digital in (+ wake, counting) | door/reed, button, PIR motion, water leak, rain gauge and flow meter (counting) | about 0.3 KB |
| Analogue | soil moisture, light (LDR), gas | about 0.3 KB |
| I2C steps | SHT3x/4x, AHT20, BMP/BME280, BH1750, SCD41 (CO2), ADS1115, MCP9808, TMP117, MLX90614, ADXL345 | about 1.5 KB with the I2C driver |
| Pulse timing | DHT11/22, ultrasonic distance | about 0.5 KB; Bluetooth may disturb the timing on nRF |
| 1-Wire | DS18B20 (waterproof probe) | about 0.5 KB |
| Digital out | relay, buzzer | about 0.2 KB; only useful with rules on the node |
| UART | particle sensors (PM2.5) | about 1 KB; suggested to skip |

First suggestion: digital in, analogue and I2C, which cover most Grove sensors
for about 2 KB.

**Out of the node:** text formatting, alarm texts, value maps, several actions
per rule, the "changed by" rule, the separate backlog and the BME280 driver.

## Questions for the user when this is picked up

1. Which interfaces (see the table)?
2. Alarms on the node (send at once on a threshold, wake on a pin), or only
   reports at a fixed interval?
3. Outputs (relay): should the node switch anything itself?
4. Owners: keep persons with device lists (about 1 KB), or send to a channel
   and one or more contacts?

## Before building

- Prototype the measuring program on the XIAO nRF52840 and measure its real
  cost.
- On the ESP32-S3, free stack first (Wi-Fi code from RAM to flash, +15 to +26 KB
  of stack measured in builds on 2026-12-04; not run on a board).
- The designer in the web client and the Android app must change together
  (catalogue format, thresholds made by the host).
