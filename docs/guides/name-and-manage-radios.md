# How to name your radios, find new ones and manage a repeater from afar

> **Type:** how-to guide · For someone with several radios (test radios, a repeater on a roof). Status: working copy; tested on a Heltec V4 and a WisMesh Tag over LoRa and USB, not yet in the field.

## Find a new radio (Android)

1. Settings > **How this phone connects**.
2. Choose **Through my radio only** (or **This phone is the node** with a radio as modem) and press **Scan for radios** (or **Scan**).
3. Press **Scan again** whenever you switch on another radio. The list is sorted by signal strength; tap a radio to use it.

## Give a radio a Bluetooth name

Connected to the radio: Settings > **Role and regions** > **Bluetooth name** (PC web client: Radios, role and regions). Type for example `FullTurtle-Tag` (letters, digits and common symbols, up to 20 characters) and save. Empty gives back the factory name `Maarse-xxxx`. The new name is advertised at once; scan again to see it.

## Manage a repeater or anchor you are an administrator of

Open the node, then **Manage**. Nothing is asked by itself, because every request costs airtime:

- **Ask for status** shows battery and a few numbers; the page says when it asked and that it is waiting.
- **Ask for the node's settings** reads name, regions, position sharing, site and Bluetooth name. Each card has its own save button.
- Radio settings keep their trial-and-confirm flow.

The administrator list can only be changed at the node itself (USB or Bluetooth), so an administrator cannot lock the owner out. A maarse-host as a node answers that its settings are changed on the host.

## How a value is changed

Every setting that can do harm if wrong is changed the same way: a row shows the value, tapping it opens a **sheet** on the phone or a **dialog** on the PC, you change it there and press Save, and a warning in plain words sits above the fields when a wrong value can break the law or the radio (radio settings: transmit power and band). This is used for the role, regions and site on the radio page and for the radio settings of a repeater you manage. Other pages still edit in place.

## Change the regions on several repeaters at once

Advanced > Tools > **Change several repeaters** (PC web client: Settings > Change several repeaters). Search and tick up to 10 repeaters, type the new regions and press the button. The repeaters are changed **one at a time**, each with its own status: Waiting, Sending, Changed, or a reason. A repeater that does not answer within 30 seconds is marked "No answer" and **nothing is queued** for it: when it can be reached, run the change again for that one. You must be an administrator of every repeater picked. Only regions can be changed this way for now; radio settings keep their trial-and-confirm flow on each repeater.

Protocol: `SetBleName`/`GetBleName` and the remote commands are in [the protocol spec](../protocol-spec.md).
