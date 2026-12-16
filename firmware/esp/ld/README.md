# Linker scripts

Copies of the ESP32-S3 linker scripts of esp-hal 1.2.2 with one change: five
optional parts of Espressif's Wi-Fi code (`.wifi0iram`, `.wifirxiram`,
`.wifislprxiram`, `.wifislpiram`, `.wifiextrairam`) run from flash instead of
RAM. That gives the main stack about 26 KB more (53,000 to 78,872 bytes,
measured in a build on 2026-12-13). Without it the stack of the Heltec V4 is
too small.

The required parts (`.iram1`, which holds the PHY and Bluetooth controller
code) stay in RAM. Wi-Fi may be a little slower.

The files have their own names (`maarse-*.x`), so the build does not depend on
the order in which the linker searches. When esp-hal is updated, make the
copies again from its build output.
