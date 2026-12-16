# How to flash a board

> **Type:** how-to · **Goal:** put Må:rse firmware on a LoRa board · **Assumes:** you know which board you have. If you are new, start with the [tutorial](../tutorials/first-node.md).
>
> **Status:** `released`. The commands are taken from [GUIDE.md](../GUIDE.md). The web flasher is live at <https://flash.maarse.dk/>. `bench-tested`: Heltec V4 and XIAO nRF52840 by cable. WisMesh Tag and XIAO ESP32-S3 build, but are not flashed.

Supported boards: `wismesh-tag`, `xiao-nrf52840`, `heltec-v4`, `xiao-esp32s3`.

## Option A: the web flasher (no tools to install)

1. Use Chrome or Edge on a computer.
2. Open `flash.html` (from the host at `/flash.html`, or from the project's Pages site).
3. Choose your board and follow the page.

- **ESP32-S3 (Heltec V4, XIAO ESP32-S3):** connect by USB. If it will not connect, hold BOOT and press RST. Your identity, contacts and mailbox are kept unless you tick *erase everything on the radio*.
- **nRF52840 (XIAO nRF52840, WisMesh Tag):** press *Start bootloader*, then *Write to USB drive* and pick the drive. If no drive appears, double-press the reset button and copy the `.uf2` file onto it. *Flash over USB* also works on a board that already has two firmware slots.

**To start over** (bad settings, or giving the radio away), tick *Erase everything on the radio* before you flash, and answer yes to the second question. Every board type can be erased; the radio gets a new identity and the Bluetooth code 123456, and nothing can be brought back. The Android app has the same switch under **You > Radio > New radio by cable**. On the nRF52840 the firmware file must be new enough to erase (not a release up to 0.9.42); the page says so otherwise. 

> **From 0.9.21, nRF52840 only:** the firmware has two slots (and rollback). Every XIAO nRF52840 and WisMesh Tag that runs an older release needs **one flash by cable** through the USB drive (UF2 bootloader 0.4.1 or newer); an update from the host or the phone is not installed. Identity, contacts and settings are kept. Going back to an older release, MeshCore or Meshtastic first needs the SoftDevice restored (Adafruit bootloader package with S140, by serial DFU).
>
> Bench-tested on a XIAO nRF52840 and a WisMesh Tag. 

**Check:** the board reconnects and shows up in the web client (USB or Bluetooth).

## Option B: build and flash yourself

Windows:

```text
.\scripts\build-firmware.ps1 <board> -Flash
```

Linux:

```text
./scripts/build-firmware.sh <board> flash
```

- **nRF52840:** the script makes `dist/maarse-<board>.uf2`. Double-click the board's reset button and drag the file onto the USB drive that appears. USB comes back after about a minute: the first start after a USB flash hangs, and the watchdog restarts the board (from firmware 0.9.12). If it has not after two minutes, or with older firmware, press reset once.
- **ESP32-S3:** the first time, the script installs Espressif's toolchain (`espup`) and `espflash`, which takes several minutes. The port must be free: stop any host that uses the board as its modem first.

**Check:** connect with the web client over **USB / serial** (Chrome or Edge) or **Bluetooth**; the status page shows the firmware version.

## Update a board that already runs Må:rse

Use the web client's *Firmware* page (USB, Bluetooth or the network). Updates are
signed: a node installs only an image signed with its built-in release key, for
its own board, with a newer version. The new firmware runs on trial for 15
minutes and the node goes back unless it is kept (the host does this by itself;
after a direct update press *Fetch status* and *Keep this version*). A repeater up a mast is updated from the ground: **Firmware > Update a repeater** sends the image over fast GFSK while you stand within about 20 metres ([technical guide](../GUIDE.md#updating-firmware-guided-from-0919)). Sending firmware over LoRa itself is `shelved` ([decision 0002](../decisions/0002-no-ota-over-lora.md)).

## If something goes wrong

| Symptom | What to try |
| --- | --- |
| ESP32 will not connect | Hold BOOT, press RST, retry |
| nRF52840 shows no USB drive | Double-press reset quickly; try another cable (some are charge-only) |
| COM port busy | Stop the host or any serial monitor using it |
| Nothing on the Heltec display | See the firmware status section of [GUIDE.md](../GUIDE.md#firmware-status-and-what-is-missing) |

Related: [Verification](../verification/README.md) · [Settings reference](../reference/settings.md)
