# 0002: No firmware updates over LoRa

- **Status:** shelved for LoRa; replaced in practice by the fast update over GFSK (released in 0.9.19)
- **Date:** 2026-11-14

> **Since this decision:** a repeater that is only on LoRa is updated with **Update a repeater** (fast GFSK from a radio within about 20 metres, from 0.9.19). See the [technical guide](../GUIDE.md#updating-firmware-guided-from-0919). What stays shelved is sending firmware over LoRa itself, hop by hop.

## Context

Nodes in the field are hard to reach. Updating them over the radio would avoid a
trip.

## Options

1. Distribute signed firmware over LoRa, hop by hop.
2. Update only over USB, Bluetooth, Wi-Fi or the network (host pushes signed
   firmware).

## Decision

Option 2. The OTA code over LoRa is kept in the repository but not pursued.
Do not propose compression, delta updates or hardware tests of it unless the
decision is reopened.

## Consequences

- A node out of reach of a GFSK session needs a visit, or a Wi-Fi/network link to a host.
- USB, Bluetooth and network updates stay supported and signed
  ([spec 6.7](../protocol-spec.md#67-firmware-update-signing)).

## Evidence

Firmware is 323 KB (nRF) and 602 KB (Heltec V4). At SF7 / 250 kHz with 10 % duty
cycle that is about 1.6 h (nRF) and 3 h (Heltec) **per hop**, and days at SF9.
