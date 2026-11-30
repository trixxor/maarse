# 0013: Repeaters stay quiet and are found with a scan

- **Status:** accepted; in the working copy, measured in the simulator, not yet tried on radios
- **Date:** 2026-11-30

## Context

Repeaters and anchors said hello every 2 to 4 minutes, and a host announced itself on the radio every 10 minutes,
whether anybody listened or not. War driving could not tell which repeaters can be reached where: a car has often
driven past before a repeater next speaks.

## Options

1. Silent: timed announces and scan answers only.
2. Silent with exceptions: as 1, plus one hello after an important change.
3. Today's hello series with a ceiling of 6 hours.

## Decision

Option 2. Forwarding nodes send by themselves every 6 hours by default (a setting), clients every 12 hours. An active
scan finds who is in reach and how well each hears the asker. Design:
[the spec](../superpowers/specs/2026-11-30-quiet-repeaters-scan-design.md).

## Consequences

- Much less airtime: see `docs/denmark/README.md`, "Quiet repeaters".
- Radios and hosts must be updated before they answer scans.
- Scans travel by radio only. War driving therefore also works with the phone as node and the radio as its modem,
  counting only answers to scans.
- Word of a change travels in one packet instead of a series; a lost one is caught by the next scan or announce.
- The XIAO nRF52840 firmware had about 0.5 KB free with update signing, so its sensor setups were switched off
  ([sensors/README.md](../../sensors/README.md#xiao-nrf52840-switched-off-for-now)); that leaves about 29 KB.
  The ESP32-S3 boards followed the same day, to free stack.
