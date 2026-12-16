#!/usr/bin/with-contenv bashio
# Starts maarse-host inside Home Assistant. Everything the person changes in the web client lives in
# /data/settings.txt; only what the add-on options and the MQTT service say is given on the command line.

DATA=/data
# The restore-protection file: kept in the add-on's data folder (the only place that survives updates).
export MAARSE_STATE_DIR="${DATA}/state"
mkdir -p "${MAARSE_STATE_DIR}"

args=(--service --data "${DATA}" --http 0.0.0.0:8080 --listen 0.0.0.0:4242 --no-lan-announce --trust-ingress)

if bashio::config.true 'public_network'; then
    args+=(--public)
fi
if bashio::config.has_value 'radio_serial'; then
    args+=(--serial "$(bashio::config 'radio_serial')")
fi
if bashio::config.has_value 'radio_wifi'; then
    args+=(--modem-ip "$(bashio::config 'radio_wifi')")
fi
if bashio::config.has_value 'modem_key'; then
    args+=(--modem-key "$(bashio::config 'modem_key')")
fi

if bashio::config.has_value 'mqtt_broker'; then
    # A broker of your own (another machine or add-on): given in the add-on's configuration.
    args+=(--mqtt "$(bashio::config 'mqtt_broker')")
    if bashio::config.has_value 'mqtt_user'; then
        args+=(--mqtt-user "$(bashio::config 'mqtt_user')")
    fi
    if bashio::config.has_value 'mqtt_password'; then
        args+=(--mqtt-pass "$(bashio::config 'mqtt_password')")
    fi
    bashio::log.info "MQTT: using the broker from the configuration ($(bashio::config 'mqtt_broker'))"
elif bashio::services.available 'mqtt' 2>/dev/null; then
    args+=(--mqtt "$(bashio::services 'mqtt' 'host'):$(bashio::services 'mqtt' 'port')")
    args+=(--mqtt-user "$(bashio::services 'mqtt' 'username')")
    args+=(--mqtt-pass "$(bashio::services 'mqtt' 'password')")
    bashio::log.info "MQTT: using the broker of Home Assistant ($(bashio::services 'mqtt' 'host'))"
else
    bashio::log.warning "No MQTT broker found. Fill in mqtt_broker (and mqtt_user, mqtt_password) in this add-on's Configuration, or install the Mosquitto broker add-on."
fi

# The access key for the web client is made when the host starts: show it in the log.
(
    for _ in $(seq 1 30); do
        if [ -s "${DATA}/access-key.txt" ]; then
            bashio::log.info "Web client: open the add-on's web page and paste this access key: $(cat "${DATA}/access-key.txt")"
            break
        fi
        sleep 1
    done
) &

# Exit code 75 means "settings were saved, start me again" (see --service).
while true; do
    /usr/local/bin/maarse-host "${args[@]}"
    code=$?
    if [ "${code}" -ne 75 ]; then
        bashio::log.error "maarse-host stopped with code ${code}"
        exit "${code}"
    fi
    bashio::log.info "Settings saved: restarting maarse-host"
done
