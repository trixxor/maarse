//! MQTT bridge: publishes received telemetry, positions and channel messages as JSON
//! to an MQTT broker, with Home Assistant MQTT discovery for the nodes'
//! sensors.
//!
//! A small MQTT 3.1.1 client (only CONNECT, PUBLISH with QoS 0 and PINGREQ)
//! written by hand, so the host does not pull in an async runtime.
//! The client runs in its own thread and reconnects by itself.
//!
//! Topics (`<prefix>` defaults to `maarse`):
//!
//! ```text
//! <prefix>/status                       "online" / "offline" (will, retained)
//! <prefix>/node/<address>/telemetry     {"battery_mv":3870, ...} (retained)
//! <prefix>/node/<address>/position      {"lat":56.155, "lon":10.215, ...} (retained)
//! <prefix>/channel/<channel>            {"from":"…", "text":"…", ...}
//! homeassistant/sensor/maarse_<short>/<key>/config   discovery (retained)
//! <prefix>/sensor/<address>/state       readings, alarm and last heard of a sensor node (retained)
//! <prefix>/sensor/<address>/alarm       an alarm raised or cleared (an event, not retained)
//! homeassistant/{sensor,binary_sensor}/maarse_s<short>/<key>/config   discovery of a sensor node
//! ```

use maarse_core::Address;
use maarse_core::appdata::{Position, Precision, Telemetry};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

const KEEPALIVE_S: u16 = 60;

#[derive(Clone, Debug)]
pub struct MqttConfig {
    /// "host:port"
    pub addr: String,
    pub prefix: String,
    pub user: Option<String>,
    pub pass: Option<String>,
}

pub struct Msg {
    pub topic: String,
    pub payload: String,
    pub retain: bool,
}

/// Handle to the MQTT thread.
pub struct Mqtt {
    tx: Sender<Msg>,
    pub prefix: String,
    /// Nodes we have sent discovery for.
    discovered: std::collections::HashSet<Address>,
    /// For each sensor node, the names its discovery was sent with: sent again when they change.
    sensors: std::collections::HashMap<Address, Vec<String>>,
    /// Messages that came in on the topics we subscribe to: (topic, payload).
    inbox: Inbox,
}

/// Where the MQTT thread leaves what the broker sends us.
type Inbox = std::sync::Arc<std::sync::Mutex<Vec<(String, String)>>>;

/// Most incoming messages kept until the node reads them (a flood is dropped).
const MAX_INBOX: usize = 100;

/// A command for an output of a sensor node, from Home Assistant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutCommand {
    /// Switch it on or off.
    Switch(bool),
    /// How many seconds a switch-on lasts (0: until switched off).
    AutoOff(u16),
}

/// One output (a relay) of a sensor node, as Home Assistant sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct SensorOutput {
    pub output: u8,
    pub name: String,
    /// The state the sensor last reported (`None`: not heard yet).
    pub on: Option<bool>,
    /// Seconds a switch-on from here lasts.
    pub auto_off_s: u16,
    /// The longest time the sensor lets it stay on (0: no limit).
    pub max_s: u16,
}

/// One measured value of a sensor node, as Home Assistant should see it.
#[derive(Clone, Debug, PartialEq)]
pub struct SensorChannel {
    pub chan: u8,
    /// The catalogue key of the kind ("temperature", "co2", ...).
    pub key: String,
    pub name: String,
    pub unit: String,
    pub value: Option<f64>,
    pub t: Option<i64>,
}

/// What the host knows about one sensor node right now.
#[derive(Clone, Debug, PartialEq)]
pub struct SensorView {
    pub addr: Address,
    pub name: String,
    pub channels: Vec<SensorChannel>,
    /// The text of the alarm that is active now, if one is.
    pub alarm: Option<String>,
    pub last_seen: i64,
    pub outputs: Vec<SensorOutput>,
}

/// An alarm raised or cleared on a sensor node.
#[derive(Clone, Debug, PartialEq)]
pub struct SensorAlarm {
    pub raised: bool,
    pub text: String,
    pub rule: u8,
    pub value: f64,
    pub unit: String,
    pub t: i64,
}

impl Mqtt {
    pub fn spawn(cfg: MqttConfig, client_id: String) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        let prefix = cfg.prefix.clone();
        let inbox = Inbox::default();
        let thread_inbox = inbox.clone();
        std::thread::spawn(move || run(cfg, client_id, rx, thread_inbox));
        Mqtt { tx, prefix, discovered: Default::default(), sensors: Default::default(), inbox }
    }

    /// The commands for sensor outputs that came in from Home Assistant since the last call:
    /// (sensor, output, what to do).
    pub fn take_commands(&mut self) -> Vec<(Address, u8, OutCommand)> {
        let list = std::mem::take(&mut *self.inbox.lock().unwrap_or_else(|e| e.into_inner()));
        list.iter().filter_map(|(topic, payload)| parse_output_command(&self.prefix, topic, payload)).collect()
    }

    fn send(&self, topic: String, payload: String, retain: bool) {
        let _ = self.tx.send(Msg { topic, payload, retain });
    }

    /// Telemetry from a node (and discovery the first time).
    pub fn telemetry(&mut self, addr: &Address, hops: u8, t: &Telemetry) {
        if self.discovered.insert(*addr) {
            for (topic, payload) in discovery(&self.prefix, addr) {
                self.send(topic, payload, true);
            }
        }
        self.send(node_topic(&self.prefix, addr, "telemetry"), telemetry_json(addr, hops, t), true);
    }

    /// The state of a sensor node (and its discovery the first time, or when a name changed).
    pub fn sensor(&mut self, v: &SensorView) {
        let names = sensor_names(v);
        if self.sensors.get(&v.addr) != Some(&names) {
            for (topic, payload) in sensor_discovery(&self.prefix, v, &names) {
                self.send(topic, payload, true);
            }
            self.sensors.insert(v.addr, names);
        }
        self.send(sensor_topic(&self.prefix, &v.addr, "state"), sensor_state_json(v), true);
    }

    /// An alarm event of a sensor node.
    pub fn sensor_alarm(&self, addr: &Address, a: &SensorAlarm) {
        self.send(sensor_topic(&self.prefix, addr, "alarm"), sensor_alarm_json(a), false);
    }

    pub fn position(&self, addr: &Address, hops: u8, p: &Position) {
        self.send(node_topic(&self.prefix, addr, "position"), position_json(addr, hops, p), true);
    }

    pub fn channel(&self, channel: &str, from: &Address, hops: u8, text: &str) {
        let name: String = channel
            .trim_start_matches('#')
            .chars()
            .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
            .collect();
        self.send(
            format!("{}/channel/{}", self.prefix, name),
            channel_json(channel, from, hops, text),
            false,
        );
    }
}

pub fn hex(a: &Address) -> String {
    a.0.iter().map(|b| format!("{b:02x}")).collect()
}

fn node_topic(prefix: &str, a: &Address, what: &str) -> String {
    format!("{prefix}/node/{}/{what}", hex(a))
}

fn sensor_topic(prefix: &str, a: &Address, what: &str) -> String {
    format!("{prefix}/sensor/{}/{what}", hex(a))
}

/// The Home Assistant device class of a catalogue kind, if there is one.
fn device_class(key: &str) -> &'static str {
    match key {
        "temperature" => "temperature",
        "humidity" => "humidity",
        "pressure" => "pressure",
        "voltage" => "voltage",
        "light" => "illuminance",
        "co2" => "carbon_dioxide",
        "distance" => "distance",
        _ => "",
    }
}

/// The name of each channel of a sensor node: its kind, with the channel number added where two share a kind.
/// The first entry is the name of the device.
fn sensor_names(v: &SensorView) -> Vec<String> {
    let short = &hex(&v.addr)[..8].to_string();
    let device = if v.name.trim().is_empty() { format!("Må:rse sensor {short}") } else { v.name.trim().to_string() };
    let mut out = vec![device];
    for c in &v.channels {
        let twins = v.channels.iter().filter(|o| o.name == c.name).count() > 1;
        out.push(if twins { format!("{} {}", c.name, c.chan) } else { c.name.clone() });
    }
    out.extend(v.outputs.iter().map(|o| o.name.clone()));
    out
}

/// Home Assistant discovery of one sensor node: a sensor per channel, an alarm and the time it was last heard.
pub fn sensor_discovery(prefix: &str, v: &SensorView, names: &[String]) -> Vec<(String, String)> {
    let full = hex(&v.addr);
    let short = &full[..8];
    let state = sensor_topic(prefix, &v.addr, "state");
    let device = format!(
        "\"device\":{{\"identifiers\":[{}],\"name\":{},\"manufacturer\":\"Må:rse\",\"model\":\"Må:rse sensor\"}}",
        json_str(&format!("maarse_sensor_{full}")),
        json_str(&names[0]),
    );
    let common = |key: &str, name: &str| {
        format!(
            "\"name\":{},\"has_entity_name\":true,\"unique_id\":{},\"object_id\":{},\"state_topic\":{},\"availability_topic\":{},{}",
            json_str(name),
            json_str(&format!("maarse_sensor_{full}_{key}")),
            json_str(&format!("maarse_s{short}_{key}")),
            json_str(&state),
            json_str(&format!("{prefix}/status")),
            device,
        )
    };
    let mut out = Vec::new();
    for (i, c) in v.channels.iter().enumerate() {
        let key = format!("ch{}", c.chan);
        let mut p = format!(
            "{{{},\"value_template\":{},\"state_class\":\"measurement\"",
            common(&key, &names[i + 1]),
            json_str(&format!("{{{{ value_json.channels['{}'].value }}}}", c.chan)),
        );
        if !c.unit.is_empty() {
            p += &format!(",\"unit_of_measurement\":{}", json_str(&c.unit));
        }
        let class = device_class(&c.key);
        if !class.is_empty() {
            p += &format!(",\"device_class\":{}", json_str(class));
        }
        p.push('}');
        out.push((format!("homeassistant/sensor/maarse_s{short}/{key}/config"), p));
    }
    out.push((
        format!("homeassistant/binary_sensor/maarse_s{short}/alarm/config"),
        format!(
            "{{{},\"value_template\":\"{{{{ 'ON' if value_json.alarm else 'OFF' }}}}\",\"payload_on\":\"ON\",\"payload_off\":\"OFF\",\"device_class\":\"problem\",\"json_attributes_topic\":{},\"json_attributes_template\":\"{{{{ {{'text': value_json.alarm_text}} | tojson }}}}\"}}",
            common("alarm", "Alarm"),
            json_str(&state),
        ),
    ));
    out.push((
        format!("homeassistant/sensor/maarse_s{short}/last_seen/config"),
        format!(
            "{{{},\"value_template\":\"{{{{ value_json.last_seen | timestamp_custom('%Y-%m-%dT%H:%M:%S+00:00', false) if value_json.last_seen else none }}}}\",\"device_class\":\"timestamp\",\"entity_category\":\"diagnostic\"}}",
            common("last_seen", "Last heard"),
        ),
    ));
    let first_out = 1 + v.channels.len();
    for (i, o) in v.outputs.iter().enumerate() {
        let n = o.output;
        let name = &names[first_out + i];
        out.push((
            format!("homeassistant/switch/maarse_s{short}/out{n}/config"),
            format!(
                "{{{},\"command_topic\":{},\"payload_on\":\"ON\",\"payload_off\":\"OFF\",\"state_on\":\"ON\",\"state_off\":\"OFF\",\"value_template\":{},\"device_class\":\"switch\"}}",
                common(&format!("out{n}"), name),
                json_str(&sensor_topic(prefix, &v.addr, &format!("set/{n}"))),
                json_str(&format!("{{% if value_json.out{n} is defined %}}{{{{ 'ON' if value_json.out{n} else 'OFF' }}}}{{% else %}}None{{% endif %}}")),
            ),
        ));
        let max = if o.max_s > 0 { o.max_s } else { 3600 };
        out.push((
            format!("homeassistant/number/maarse_s{short}/autooff{n}/config"),
            format!(
                "{{{},\"command_topic\":{},\"value_template\":{},\"min\":0,\"max\":{max},\"step\":1,\"mode\":\"box\",\"unit_of_measurement\":\"s\",\"entity_category\":\"config\"}}",
                common(&format!("autooff{n}"), &format!("{name}: switch off again after")),
                json_str(&sensor_topic(prefix, &v.addr, &format!("autooff/{n}"))),
                json_str(&format!("{{{{ value_json.auto_off{n} }}}}")),
            ),
        ));
    }
    out
}

/// Reads a command from Home Assistant: `<prefix>/sensor/<32 hex digits>/set/<n>` with
/// `ON` or `OFF`, or `<prefix>/sensor/<32 hex digits>/autooff/<n>` with a number of seconds.
/// Anything else (other payloads, numbers that are not seconds) is `None`.
pub fn parse_output_command(prefix: &str, topic: &str, payload: &str) -> Option<(Address, u8, OutCommand)> {
    let rest = topic.strip_prefix(prefix)?.strip_prefix("/sensor/")?;
    let mut parts = rest.split('/');
    let (id, what, n) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || id.len() != 32 {
        return None;
    }
    let bytes: Vec<u8> = (0..32).step_by(2).map(|i| u8::from_str_radix(id.get(i..i + 2)?, 16).ok()).collect::<Option<_>>()?;
    let addr = Address::from_slice(&bytes)?;
    let output: u8 = n.parse().ok()?;
    let payload = payload.trim();
    let cmd = match what {
        "set" if payload.eq_ignore_ascii_case("on") => OutCommand::Switch(true),
        "set" if payload.eq_ignore_ascii_case("off") => OutCommand::Switch(false),
        "autooff" => {
            let secs: f64 = payload.parse().ok()?;
            if !secs.is_finite() || !(0.0..=65535.0).contains(&secs) {
                return None;
            }
            OutCommand::AutoOff(secs.round() as u16)
        }
        _ => return None,
    };
    Some((addr, output, cmd))
}

pub fn sensor_state_json(v: &SensorView) -> String {
    let mut s = String::from("{\"channels\":{");
    for (i, c) in v.channels.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s += &format!("\"{}\":{{\"name\":{},\"unit\":{}", c.chan, json_str(&c.name), json_str(&c.unit));
        if let Some(x) = c.value {
            s += &format!(",\"value\":{}", num(x));
        }
        if let Some(t) = c.t {
            s += &format!(",\"t\":{t}");
        }
        s.push('}');
    }
    s += &format!(
        "}},\"alarm\":{},\"alarm_text\":{},\"last_seen\":{},\"name\":{}",
        v.alarm.is_some(),
        json_str(v.alarm.as_deref().unwrap_or("")),
        v.last_seen,
        json_str(&v.name),
    );
    for o in &v.outputs {
        if let Some(on) = o.on {
            s += &format!(",\"out{}\":{on}", o.output);
        }
        s += &format!(",\"auto_off{}\":{}", o.output, o.auto_off_s);
    }
    s.push('}');
    s
}

pub fn sensor_alarm_json(a: &SensorAlarm) -> String {
    format!(
        "{{\"raised\":{},\"text\":{},\"rule\":{},\"value\":{},\"unit\":{},\"t\":{}}}",
        a.raised,
        json_str(&a.text),
        a.rule,
        num(a.value),
        json_str(&a.unit),
        a.t
    )
}

/// A number as JSON (never NaN or infinity, which JSON cannot hold).
fn num(x: f64) -> String {
    if x.is_finite() { format!("{x}") } else { "null".into() }
}

/// JSON string with quotes and escaping.
pub fn json_str(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

pub fn telemetry_json(addr: &Address, hops: u8, t: &Telemetry) -> String {
    let mut s = format!("{{\"node\":{},\"hops\":{hops}", json_str(&hex(addr)));
    if t.battery_mv > 0 {
        s += &format!(
            ",\"battery_mv\":{},\"battery_v\":{:.3},\"battery_percent\":{}",
            t.battery_mv,
            t.battery_mv as f32 / 1000.0,
            maarse_core::battery::percent(t.battery_mv)
        );
    }
    s += &format!(",\"ext_power\":{},\"energy\":{},\"uptime_s\":{}", t.ext_power, t.energy, t.uptime_s);
    if let Some(d) = t.temp_dc {
        s += &format!(",\"temperature_c\":{:.1}", d as f32 / 10.0);
    }
    s.push('}');
    s
}

pub fn position_json(addr: &Address, hops: u8, p: &Position) -> String {
    let prec = match p.precision {
        Precision::Km10 => "10km",
        Precision::Km1 => "1km",
        Precision::Precise => "precise",
        Precision::Off => "off",
    };
    format!(
        "{{\"node\":{},\"hops\":{hops},\"lat\":{:.5},\"lon\":{:.5},\"precision\":{}}}",
        json_str(&hex(addr)),
        p.lat_e7 as f64 / 1e7,
        p.lon_e7 as f64 / 1e7,
        json_str(prec)
    )
}

pub fn channel_json(channel: &str, from: &Address, hops: u8, text: &str) -> String {
    format!(
        "{{\"channel\":{},\"from\":{},\"hops\":{hops},\"text\":{}}}",
        json_str(channel),
        json_str(&hex(from)),
        json_str(text)
    )
}

/// Home Assistant discovery: one sensor per value in the telemetry.
pub fn discovery(prefix: &str, addr: &Address) -> Vec<(String, String)> {
    let full = hex(addr);
    let short = &full[..8];
    let state = node_topic(prefix, addr, "telemetry");
    // (key, name, unit, device_class, template)
    let sensors: [(&str, &str, &str, &str, &str); 6] = [
        ("battery_v", "Battery voltage", "V", "voltage", "{{ value_json.battery_v }}"),
        ("battery", "Battery", "%", "battery", "{{ value_json.battery_percent }}"),
        ("energy", "Energy status", "", "", "{{ value_json.energy }}"),
        ("uptime", "Uptime", "s", "duration", "{{ value_json.uptime_s }}"),
        ("temperature", "Temperature", "°C", "temperature", "{{ value_json.temperature_c }}"),
        ("hops", "Hops", "", "", "{{ value_json.hops }}"),
    ];
    sensors
        .iter()
        .map(|(key, name, unit, class, tpl)| {
            let mut p = format!(
                "{{\"name\":{},\"unique_id\":{},\"object_id\":{},\"state_topic\":{},\"value_template\":{},\
                 \"availability_topic\":{},\"state_class\":\"measurement\"",
                json_str(name),
                json_str(&format!("maarse_{full}_{key}")),
                json_str(&format!("maarse_{short}_{key}")),
                json_str(&state),
                json_str(tpl),
                json_str(&format!("{prefix}/status")),
            );
            if !unit.is_empty() {
                p += &format!(",\"unit_of_measurement\":{}", json_str(unit));
            }
            if !class.is_empty() {
                p += &format!(",\"device_class\":{}", json_str(class));
            }
            p += &format!(
                ",\"device\":{{\"identifiers\":[{}],\"name\":{},\"manufacturer\":\"Må:rse\",\"model\":\"Må:rse-node\"}}}}",
                json_str(&format!("maarse_{full}")),
                json_str(&format!("Må:rse {short}")),
            );
            (format!("homeassistant/sensor/maarse_{short}/{key}/config"), p)
        })
        .collect()
}

// ---------- MQTT 3.1.1 ----------

fn remaining_length(mut n: usize, out: &mut Vec<u8>) {
    loop {
        let mut b = (n % 128) as u8;
        n /= 128;
        if n > 0 {
            b |= 0x80;
        }
        out.push(b);
        if n == 0 {
            break;
        }
    }
}

fn mqtt_str(s: &[u8], out: &mut Vec<u8>) {
    out.extend_from_slice(&(s.len() as u16).to_be_bytes());
    out.extend_from_slice(s);
}

/// CONNECT with clean session, will `<prefix>/status` = "offline" (retained)
/// and optional user name/password.
pub fn connect_packet(client_id: &str, cfg: &MqttConfig) -> Vec<u8> {
    let mut v = Vec::new();
    mqtt_str(b"MQTT", &mut v);
    v.push(4); // protocol level 3.1.1
    let mut flags = 0x02 | 0x04 | 0x20; // clean session, will, will retain
    if cfg.user.is_some() {
        flags |= 0x80;
    }
    if cfg.pass.is_some() {
        flags |= 0x40;
    }
    v.push(flags);
    v.extend_from_slice(&KEEPALIVE_S.to_be_bytes());
    mqtt_str(client_id.as_bytes(), &mut v);
    mqtt_str(format!("{}/status", cfg.prefix).as_bytes(), &mut v);
    mqtt_str(b"offline", &mut v);
    if let Some(u) = &cfg.user {
        mqtt_str(u.as_bytes(), &mut v);
    }
    if let Some(p) = &cfg.pass {
        mqtt_str(p.as_bytes(), &mut v);
    }
    let mut out = vec![0x10];
    remaining_length(v.len(), &mut out);
    out.extend_from_slice(&v);
    out
}

pub fn publish_packet(topic: &str, payload: &[u8], retain: bool) -> Vec<u8> {
    let mut v = Vec::new();
    mqtt_str(topic.as_bytes(), &mut v);
    v.extend_from_slice(payload);
    let mut out = vec![0x30 | retain as u8];
    remaining_length(v.len(), &mut out);
    out.extend_from_slice(&v);
    out
}

/// SUBSCRIBE to these topic filters, QoS 0.
pub fn subscribe_packet(id: u16, filters: &[String]) -> Vec<u8> {
    let mut v = id.to_be_bytes().to_vec();
    for f in filters {
        mqtt_str(f.as_bytes(), &mut v);
        v.push(0);
    }
    let mut out = vec![0x82];
    remaining_length(v.len(), &mut out);
    out.extend_from_slice(&v);
    out
}

/// Decodes a PUBLISH packet: (topic, data, retain, bytes used). A packet with a QoS above 0 has its id skipped.
pub fn parse_publish(b: &[u8]) -> Option<(String, Vec<u8>, bool, usize)> {
    if b.first()? & 0xF0 != 0x30 {
        return None;
    }
    let (len, n) = read_remaining(&b[1..])?;
    let body = b.get(1 + n..1 + n + len)?;
    let tl = u16::from_be_bytes([*body.first()?, *body.get(1)?]) as usize;
    let topic = String::from_utf8(body.get(2..2 + tl)?.to_vec()).ok()?;
    let at = 2 + tl + if b[0] >> 1 & 3 != 0 { 2 } else { 0 };
    Some((topic, body.get(at..)?.to_vec(), b[0] & 1 != 0, 1 + n + len))
}

/// Length of the packet at the start of `b`, if all of it is there: any kind of packet.
fn packet_len(b: &[u8]) -> Option<usize> {
    let (len, n) = read_remaining(b.get(1..)?)?;
    (b.len() >= 1 + n + len).then_some(1 + n + len)
}

fn read_remaining(b: &[u8]) -> Option<(usize, usize)> {
    let mut v = 0usize;
    for (i, &x) in b.iter().take(4).enumerate() {
        v |= ((x & 0x7f) as usize) << (7 * i);
        if x & 0x80 == 0 {
            return Some((v, i + 1));
        }
    }
    None
}

/// Retained messages kept for a new connection (the broker may have lost them, and ones made while it was down are not lost).
const MAX_RETAINED: usize = 4000;

fn session(cfg: &MqttConfig, client_id: &str, rx: &Receiver<Msg>, retained: &mut std::collections::HashMap<String, String>, inbox: &Inbox) -> std::io::Result<bool> {
    let mut s = TcpStream::connect(&cfg.addr)?;
    s.set_nodelay(true)?;
    s.set_read_timeout(Some(Duration::from_secs(10)))?;
    s.write_all(&connect_packet(client_id, cfg))?;
    let mut ack = [0u8; 4];
    s.read_exact(&mut ack)?;
    if ack[0] != 0x20 || ack[3] != 0 {
        eprintln!("MQTT: the broker rejected the connection (code {})", ack[3]);
        return Ok(false);
    }
    println!("  MQTT:     connected to {}", cfg.addr);
    // Commands for sensor outputs (switches and numbers in Home Assistant).
    let filters = [format!("{}/sensor/+/set/+", cfg.prefix), format!("{}/sensor/+/autooff/+", cfg.prefix)];
    s.write_all(&subscribe_packet(1, &filters))?;
    s.write_all(&publish_packet(&format!("{}/status", cfg.prefix), b"online", true))?;
    for (topic, payload) in retained.iter() {
        s.write_all(&publish_packet(topic, payload.as_bytes(), true))?;
    }
    // What the broker sends: commands go to the inbox; the answers to our own packets (SUBACK, PINGRESP) are dropped.
    let mut r = s.try_clone()?;
    r.set_read_timeout(None)?;
    let inbox = inbox.clone();
    std::thread::spawn(move || {
        let (mut buf, mut b) = (Vec::<u8>::new(), [0u8; 1024]);
        while let Ok(n) = r.read(&mut b) {
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&b[..n]);
            while let Some(used) = packet_len(&buf) {
                if buf[0] & 0xF0 == 0x30
                    && let Some((topic, data, _, _)) = parse_publish(&buf[..used])
                {
                    let mut list = inbox.lock().unwrap_or_else(|e| e.into_inner());
                    if list.len() < MAX_INBOX {
                        list.push((topic, String::from_utf8_lossy(&data).into_owned()));
                    }
                }
                buf.drain(..used);
            }
            // A broken stream must not grow without end.
            if buf.len() > 8192 {
                break;
            }
        }
    });
    let mut last = Instant::now();
    loop {
        match rx.recv_timeout(Duration::from_secs(KEEPALIVE_S as u64 / 2)) {
            Ok(m) => {
                s.write_all(&publish_packet(&m.topic, m.payload.as_bytes(), m.retain))?;
                remember(retained, m);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                let _ = s.write_all(&[0xE0, 0]); // DISCONNECT
                return Ok(true);
            }
        }
        if last.elapsed() >= Duration::from_secs(KEEPALIVE_S as u64 / 2) {
            s.write_all(&[0xC0, 0])?; // PINGREQ
            last = Instant::now();
        }
    }
}

fn remember(retained: &mut std::collections::HashMap<String, String>, m: Msg) {
    if m.retain && (retained.len() < MAX_RETAINED || retained.contains_key(&m.topic)) {
        retained.insert(m.topic, m.payload);
    }
}

fn run(cfg: MqttConfig, client_id: String, rx: Receiver<Msg>, inbox: Inbox) {
    let mut retained = std::collections::HashMap::new();
    loop {
        match session(&cfg, &client_id, &rx, &mut retained, &inbox) {
            Ok(true) => return,
            Ok(false) => {}
            Err(e) => eprintln!("MQTT: {}: {e} (retrying in 10 s)", cfg.addr),
        }
        std::thread::sleep(Duration::from_secs(10));
        // Events that arrived while we were down are discarded (QoS 0); the latest retained state is kept for the next connection.
        while let Ok(m) = rx.try_recv() {
            remember(&mut retained, m);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn cfg(addr: String) -> MqttConfig {
        MqttConfig { addr, prefix: "maarse".into(), user: Some("u".into()), pass: Some("p".into()) }
    }

    #[test]
    fn packets() {
        let p = publish_packet("a/b", b"hi!", true);
        assert_eq!(p, [0x31, 8, 0, 3, b'a', b'/', b'b', b'h', b'i', b'!']);
        assert_eq!(parse_publish(&p), Some(("a/b".into(), b"hi!".to_vec(), true, p.len())));
        let big = publish_packet("t", &[0u8; 200], false);
        assert_eq!(&big[..3], &[0x30, 203 & 0x7f | 0x80, 1]);
        assert_eq!(parse_publish(&big).unwrap().1.len(), 200);
        let c = connect_packet("maarse-1", &cfg("x".into()));
        assert_eq!(c[0], 0x10);
        assert_eq!(&c[2..9], &[0, 4, b'M', b'Q', b'T', b'T', 4]);
        assert_eq!(c[9], 0x80 | 0x40 | 0x20 | 0x04 | 0x02);
    }

    #[test]
    fn json_payloads() {
        let a = Address([0xab; 16]);
        let t = Telemetry { battery_mv: 3870, ext_power: false, energy: 2, uptime_s: 61, temp_dc: Some(215) };
        let j = telemetry_json(&a, 1, &t);
        assert_eq!(
            j,
            format!(
                "{{\"node\":\"{}\",\"hops\":1,\"battery_mv\":3870,\"battery_v\":3.870,\"battery_percent\":70,\
                 \"ext_power\":false,\"energy\":2,\"uptime_s\":61,\"temperature_c\":21.5}}",
                "ab".repeat(16)
            )
        );
        let j = telemetry_json(&a, 0, &Telemetry { ext_power: true, energy: 3, ..Default::default() });
        assert!(!j.contains("battery"));
        let p = Position { precision: Precision::Km1, lat_e7: 561_550_000, lon_e7: 102_150_000 };
        assert!(position_json(&a, 2, &p).contains("\"lat\":56.15500,\"lon\":10.21500,\"precision\":\"1km\""));
        let c = channel_json("#aarhus", &a, 3, "hi \"world\"\n");
        assert!(c.ends_with("\"text\":\"hi \\\"world\\\"\\n\"}"));
        assert_eq!(json_str("\u{1}"), "\"\\u0001\"");
    }

    #[test]
    fn home_assistant_discovery() {
        let a = Address([0x12; 16]);
        let d = discovery("maarse", &a);
        assert_eq!(d.len(), 6);
        let (topic, p) = &d[0];
        assert_eq!(topic, "homeassistant/sensor/maarse_12121212/battery_v/config");
        assert!(p.contains(&format!("\"state_topic\":\"maarse/node/{}/telemetry\"", "12".repeat(16))));
        assert!(p.contains("\"unit_of_measurement\":\"V\""));
        assert!(p.contains("\"device_class\":\"voltage\""));
        assert!(p.contains("\"availability_topic\":\"maarse/status\""));
        assert!(p.contains(&format!("\"identifiers\":[\"maarse_{}\"]", "12".repeat(16))));
        assert!(!d[2].1.contains("unit_of_measurement"), "energy status has no unit");
        for (_, p) in &d {
            assert!(p.starts_with('{') && p.ends_with("}}"), "{p}");
            assert_eq!(p.matches('{').count(), p.matches('}').count(), "{p}");
        }
    }

    fn view() -> SensorView {
        let ch = |chan, key: &str, name: &str, unit: &str, value| SensorChannel {
            chan,
            key: key.into(),
            name: name.into(),
            unit: unit.into(),
            value,
            t: Some(1_765_800_000),
        };
        SensorView {
            addr: Address([0x34; 16]),
            name: "Garage \"north\"".into(),
            channels: vec![ch(1, "temperature", "Temperature", "°C", Some(21.4)), ch(2, "temperature", "Temperature", "°C", None), ch(3, "digital", "Pin", "", Some(1.0))],
            alarm: Some("Frost".into()),
            last_seen: 1_765_800_100,
            outputs: Vec::new(),
        }
    }

    fn view_with_relay() -> SensorView {
        let mut v = view();
        v.outputs = vec![SensorOutput { output: 0, name: "Pump".into(), on: Some(true), auto_off_s: 90, max_s: 600 }, SensorOutput { output: 1, name: "Lamp".into(), on: None, auto_off_s: 0, max_s: 0 }];
        v
    }

    #[test]
    fn sensor_state_and_alarm_json() {
        let j: serde_json::Value = serde_json::from_str(&sensor_state_json(&view())).unwrap();
        assert_eq!(j["channels"]["1"]["value"], 21.4);
        assert_eq!(j["channels"]["1"]["unit"], "°C");
        assert!(j["channels"]["2"].get("value").is_none(), "no reading yet: no value");
        assert_eq!(j["alarm"], true);
        assert_eq!(j["alarm_text"], "Frost");
        assert_eq!(j["name"], "Garage \"north\"");
        let a = SensorAlarm { raised: false, text: "Back to normal".into(), rule: 2, value: f64::NAN, unit: "°C".into(), t: 5 };
        let j: serde_json::Value = serde_json::from_str(&sensor_alarm_json(&a)).unwrap();
        assert_eq!(j["raised"], false);
        assert!(j["value"].is_null(), "NaN must not break the JSON");
    }

    #[test]
    fn sensor_discovery_is_valid_json_with_device_classes() {
        let v = view();
        let names = sensor_names(&v);
        assert_eq!(names, ["Garage \"north\"", "Temperature 1", "Temperature 2", "Pin"], "two of a kind get their number");
        let d = sensor_discovery("maarse", &v, &names);
        assert_eq!(d.len(), 3 + 2);
        let short = "34343434";
        assert_eq!(d[0].0, format!("homeassistant/sensor/maarse_s{short}/ch1/config"));
        assert_eq!(d[3].0, format!("homeassistant/binary_sensor/maarse_s{short}/alarm/config"));
        assert_eq!(d[4].0, format!("homeassistant/sensor/maarse_s{short}/last_seen/config"));
        for (_, p) in &d {
            let j: serde_json::Value = serde_json::from_str(p).unwrap_or_else(|e| panic!("{e}: {p}"));
            assert_eq!(j["device"]["identifiers"][0], format!("maarse_sensor_{}", "34".repeat(16)));
            assert_eq!(j["state_topic"], format!("maarse/sensor/{}/state", "34".repeat(16)));
            assert_eq!(j["availability_topic"], "maarse/status");
        }
        let c1: serde_json::Value = serde_json::from_str(&d[0].1).unwrap();
        assert_eq!(c1["device_class"], "temperature");
        assert_eq!(c1["unit_of_measurement"], "°C");
        assert_eq!(c1["value_template"], "{{ value_json.channels['1'].value }}");
        let pin: serde_json::Value = serde_json::from_str(&d[2].1).unwrap();
        assert!(pin.get("device_class").is_none() && pin.get("unit_of_measurement").is_none());
        assert_eq!(serde_json::from_str::<serde_json::Value>(&d[3].1).unwrap()["device_class"], "problem");
        assert_eq!(serde_json::from_str::<serde_json::Value>(&d[4].1).unwrap()["device_class"], "timestamp");
        let unnamed = SensorView { name: String::new(), ..v };
        assert_eq!(sensor_names(&unnamed)[0], "Må:rse sensor 34343434");
    }

    /// Discovery is sent once, again when a name changes, and the retained messages are replayed after a reconnect.
    #[test]
    fn sensor_discovery_resent_on_change_and_replayed() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut m = Mqtt { tx, prefix: "maarse".into(), discovered: Default::default(), sensors: Default::default(), inbox: Default::default() };
        let mut v = view();
        m.sensor(&v);
        let first: Vec<Msg> = rx.try_iter().collect();
        assert_eq!(first.len(), 5 + 1, "discovery and state");
        m.sensor(&v);
        assert_eq!(rx.try_iter().count(), 1, "state only");
        v.name = "Shed".into();
        m.sensor(&v);
        assert_eq!(rx.try_iter().count(), 5 + 1, "the name changed: discovery again");
        let mut kept = std::collections::HashMap::new();
        for msg in first {
            remember(&mut kept, msg);
        }
        assert_eq!(kept.len(), 5 + 1, "everything retained is kept for a new connection");
    }

    /// A small mock broker: accepts CONNECT, answers CONNACK and collects
    /// PUBLISH packets.
    #[test]
    fn publishes_to_broker() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        let broker = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            // CONNECT
            let n = s.read(&mut tmp).unwrap();
            buf.extend_from_slice(&tmp[..n]);
            assert_eq!(buf[0], 0x10);
            let (len, k) = read_remaining(&buf[1..]).unwrap();
            let connect = buf.drain(..1 + k + len).collect::<Vec<u8>>();
            s.write_all(&[0x20, 2, 0, 0]).unwrap();
            let mut got = Vec::new();
            while got.len() < 4 {
                while let Some(used) = packet_len(&buf) {
                    // The subscription is not a publish: skip it.
                    if let Some((t, p, r, _)) = parse_publish(&buf[..used]) {
                        got.push((t, String::from_utf8(p).unwrap(), r));
                    }
                    buf.drain(..used);
                }
                if got.len() >= 4 {
                    break;
                }
                let n = s.read(&mut tmp).unwrap();
                assert!(n > 0);
                buf.extend_from_slice(&tmp[..n]);
            }
            (connect, got)
        });
        let mut m = Mqtt::spawn(cfg(addr), "maarse-test".into());
        let a = Address([7; 16]);
        m.telemetry(&a, 1, &Telemetry { battery_mv: 3700, energy: 2, ..Default::default() });
        let (connect, got) = broker.join().unwrap();
        assert!(connect.windows(7).any(|w| w == b"offline"));
        assert_eq!(got[0], ("maarse/status".into(), "online".into(), true));
        assert!(got[1].0.starts_with("homeassistant/sensor/maarse_07070707/"));
        assert!(got.iter().all(|g| g.2), "everything is retained");
        drop(m);
    }

    // ---------------------------------------------------------------- outputs

    #[test]
    fn subscribe_packet_has_the_filter() {
        let p = subscribe_packet(7, &["maarse/sensor/+/set/+".to_string()]);
        assert_eq!(p[0], 0x82);
        assert_eq!(&p[2..4], &[0, 7], "packet id");
        assert_eq!(&p[4..6], &[0, 21], "length of the filter");
        assert_eq!(&p[6..27], b"maarse/sensor/+/set/+");
        assert_eq!(p[27], 0, "QoS 0");
        assert_eq!(p[1] as usize, p.len() - 2);
    }

    #[test]
    fn on_and_off_become_output_commands() {
        let id = "34".repeat(16);
        let a = Address([0x34; 16]);
        let get = |t: &str, p: &str| parse_output_command("maarse", &format!("maarse/sensor/{id}/{t}"), p);
        assert_eq!(get("set/0", "ON"), Some((a, 0, OutCommand::Switch(true))));
        assert_eq!(get("set/1", "off"), Some((a, 1, OutCommand::Switch(false))));
        assert_eq!(get("set/0", " ON\n"), Some((a, 0, OutCommand::Switch(true))));
        assert_eq!(get("autooff/0", "90"), Some((a, 0, OutCommand::AutoOff(90))));
        assert_eq!(get("autooff/0", "90.4"), Some((a, 0, OutCommand::AutoOff(90))));
        assert_eq!(get("autooff/1", "0"), Some((a, 1, OutCommand::AutoOff(0))));
    }

    #[test]
    fn other_payloads_and_unknown_outputs_are_ignored() {
        let id = "34".repeat(16);
        let get = |t: &str, p: &str| parse_output_command("maarse", &format!("maarse/sensor/{id}/{t}"), p);
        for (t, p) in [("set/0", "TOGGLE"), ("set/0", ""), ("set/0", "1"), ("set/x", "ON"), ("set/300", "ON"), ("set/0/extra", "ON"), ("state", "ON"),
                       ("autooff/0", "-5"), ("autooff/0", "70000"), ("autooff/0", "NaN"), ("autooff/0", "soon"), ("autooff/0", "inf")] {
            assert_eq!(get(t, p), None, "{t} {p}");
        }
        assert_eq!(parse_output_command("maarse", "maarse/sensor/1234/set/0", "ON"), None, "a short id");
        assert_eq!(parse_output_command("maarse", &format!("other/sensor/{id}/set/0"), "ON"), None, "another prefix");
        assert_eq!(parse_output_command("maarse", &format!("maarse/sensor/{}/set/0", "zz".repeat(16)), "ON"), None, "not hex");
    }

    #[test]
    fn discovery_has_a_switch_and_a_number_per_output() {
        let v = view_with_relay();
        let names = sensor_names(&v);
        assert_eq!(&names[4..], ["Pump", "Lamp"]);
        let d = sensor_discovery("maarse", &v, &names);
        assert_eq!(d.len(), 3 + 2 + 4);
        let short = "34343434";
        let find = |topic: String| -> serde_json::Value {
            let (_, p) = d.iter().find(|(t, _)| *t == topic).unwrap_or_else(|| panic!("no {topic}"));
            serde_json::from_str(p).unwrap_or_else(|e| panic!("{e}: {p}"))
        };
        let sw = find(format!("homeassistant/switch/maarse_s{short}/out0/config"));
        let id = "34".repeat(16);
        assert_eq!(sw["command_topic"], format!("maarse/sensor/{id}/set/0"));
        assert_eq!((sw["payload_on"].clone(), sw["payload_off"].clone(), sw["name"].clone()), ("ON".into(), "OFF".into(), "Pump".into()));
        assert_eq!(sw["state_topic"], format!("maarse/sensor/{id}/state"));
        assert!(sw["value_template"].as_str().unwrap().contains("value_json.out0"));
        assert_eq!(sw["availability_topic"], "maarse/status");
        let num = find(format!("homeassistant/number/maarse_s{short}/autooff0/config"));
        assert_eq!(num["command_topic"], format!("maarse/sensor/{id}/autooff/0"));
        assert_eq!((num["min"].clone(), num["max"].clone()), (0.into(), 600.into()), "the longest time the sensor allows");
        assert_eq!(num["value_template"], "{{ value_json.auto_off0 }}");
        assert_eq!(find(format!("homeassistant/number/maarse_s{short}/autooff1/config"))["max"], 3600, "no limit set: an hour");
        // A switch and a number do not clash with the sensors of the same device.
        let ids: std::collections::HashSet<_> = d.iter().map(|(_, p)| serde_json::from_str::<serde_json::Value>(p).unwrap()["unique_id"].to_string()).collect();
        assert_eq!(ids.len(), d.len());
    }

    #[test]
    fn the_state_has_the_relay_only_when_it_is_known() {
        let j: serde_json::Value = serde_json::from_str(&sensor_state_json(&view_with_relay())).unwrap();
        assert_eq!(j["out0"], true);
        assert!(j.get("out1").is_none(), "not heard yet: no state, the switch shows unknown");
        assert_eq!((j["auto_off0"].clone(), j["auto_off1"].clone()), (90.into(), 0.into()));
        assert_eq!(j["channels"]["3"]["name"], "Pin", "the sensors are still there");
    }

    /// What the mock broker got from one client.
    #[derive(Debug, PartialEq)]
    enum Got {
        Publish(String, String),
        Subscribe(Vec<String>),
    }

    /// Accepts one client: answers CONNECT and SUBSCRIBE, and collects what comes until `done`.
    fn broker_reads(l: &TcpListener, done: impl Fn(&[Got]) -> bool, then_send: Vec<u8>) -> Vec<Got> {
        let (mut s, _) = l.accept().unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let (mut buf, mut tmp, mut got) = (Vec::<u8>::new(), [0u8; 4096], Vec::new());
        let mut connected = false;
        loop {
            while let Some(used) = packet_len(&buf) {
                let pk: Vec<u8> = buf.drain(..used).collect();
                let (_, n) = read_remaining(&pk[1..]).unwrap();
                match pk[0] & 0xF0 {
                    0x10 => {
                        connected = true;
                        s.write_all(&[0x20, 2, 0, 0]).unwrap();
                    }
                    0x30 => {
                        let (t, p, _, _) = parse_publish(&pk).unwrap();
                        got.push(Got::Publish(t, String::from_utf8(p).unwrap()));
                    }
                    0x80 => {
                        let (mut b, mut filters) = (&pk[1 + n + 2..], Vec::new());
                        while b.len() >= 3 {
                            let l = u16::from_be_bytes([b[0], b[1]]) as usize;
                            filters.push(String::from_utf8(b[2..2 + l].to_vec()).unwrap());
                            b = &b[2 + l + 1..];
                        }
                        s.write_all(&[0x90, 3, pk[1 + n], pk[2 + n], 0]).unwrap();
                        got.push(Got::Subscribe(filters));
                        if !then_send.is_empty() {
                            s.write_all(&then_send).unwrap();
                        }
                    }
                    _ => {}
                }
            }
            if connected && done(&got) {
                return got;
            }
            let n = s.read(&mut tmp).unwrap();
            assert!(n > 0, "the client hung up");
            buf.extend_from_slice(&tmp[..n]);
        }
    }

    #[test]
    fn an_incoming_publish_is_read_from_the_stream_and_the_subscription_is_made_again_after_a_reconnect() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        let id = "34".repeat(16);
        // Two commands in one write, the second one cut in two: the stream must be put together.
        let mut wire = publish_packet(&format!("maarse/sensor/{id}/set/0"), b"ON", false);
        let second = publish_packet(&format!("maarse/sensor/{id}/autooff/0"), b"45", false);
        wire.extend_from_slice(&second);
        let want = vec!["maarse/sensor/+/set/+".to_string(), "maarse/sensor/+/autooff/+".to_string()];
        let mut m = Mqtt::spawn(cfg(addr.clone()), "maarse-test".into());
        let got = broker_reads(&l, |g| g.iter().any(|x| matches!(x, Got::Publish(t, _) if t == "maarse/status")), wire);
        assert_eq!(got[0], Got::Subscribe(want.clone()), "subscribed before anything is published");
        let mut cmds = Vec::new();
        for _ in 0..100 {
            cmds.extend(m.take_commands());
            if cmds.len() >= 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let a = Address([0x34; 16]);
        assert_eq!(cmds, vec![(a, 0, OutCommand::Switch(true)), (a, 0, OutCommand::AutoOff(45))]);
        assert!(m.take_commands().is_empty(), "read once");
        drop(m);
        // A second connection (the broker was away): the subscription is made again.
        let (tx, rx) = std::sync::mpsc::channel::<Msg>();
        let (cfg2, inbox) = (cfg(addr), Inbox::default());
        let client = std::thread::spawn(move || session(&cfg2, "maarse-test", &rx, &mut Default::default(), &inbox));
        let got = broker_reads(&l, |g| g.len() >= 2, Vec::new());
        assert_eq!(got[0], Got::Subscribe(want));
        drop(tx);
        client.join().unwrap().unwrap();
    }

    #[test]
    fn a_command_flood_is_dropped_and_a_broken_stream_does_not_grow_without_end() {
        let inbox = Inbox::default();
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        let id = "34".repeat(16);
        let mut wire = Vec::new();
        for _ in 0..(MAX_INBOX + 50) {
            wire.extend_from_slice(&publish_packet(&format!("maarse/sensor/{id}/set/0"), b"ON", false));
        }
        let (tx, rx) = std::sync::mpsc::channel::<Msg>();
        let (cfg2, inbox2) = (cfg(addr), inbox.clone());
        let client = std::thread::spawn(move || session(&cfg2, "maarse-test", &rx, &mut Default::default(), &inbox2));
        broker_reads(&l, |g| g.iter().any(|x| matches!(x, Got::Publish(t, _) if t == "maarse/status")), wire);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(inbox.lock().unwrap().len(), MAX_INBOX);
        drop(tx);
        client.join().unwrap().unwrap();
    }
}
