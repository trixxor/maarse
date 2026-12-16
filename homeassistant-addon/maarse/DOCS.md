# Må:rse

Runs the Må:rse host inside Home Assistant. Your Må:rse sensors show up as devices in Home Assistant
(through the MQTT integration), with their values, an alarm and when they were last heard.

Step by step: https://github.com/trixxor/maarse/blob/main/docs/guides/home-assistant.md

## Options

- **public_network**: connect to the open Må:rse network over the internet (default on). Sensors that keep their
  history on a server reach Home Assistant through it, with up to five minutes of delay.
- **radio_serial**: a Må:rse radio on USB, for example `/dev/ttyACM0`. Leave empty if you have none.
- **radio_wifi**: a Må:rse Wi-Fi modem, `host:port`. Leave empty if you have none.
- **modem_key**: the passphrase of the Wi-Fi modem, if it has one.
- **mqtt_broker**, **mqtt_user**, **mqtt_password**: a broker of your own, as `host:port`, if it is not the Mosquitto
  add-on (which is found by itself). Use the broker machine's address, not `localhost`.

Everything else (account, sensors, roles) is set in the web client. It opens from **Må:rse** in the side menu of
Home Assistant (no key needed: you are logged in to Home Assistant), or on port 8765 from **Open web UI**, which asks
for an access key: it is in the add-on's **Log** tab right after the start.

Updating: Home Assistant shows an Update button when a new version is published. Your account, sensors and
settings are kept in the add-on's data folder and are part of Home Assistant's backups.
