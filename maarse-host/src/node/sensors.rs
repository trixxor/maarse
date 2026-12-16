//! Sensor nodes, the node side of the host: messages from sensors are kept
//! (see `crate::sensors`), commands for a sensor go to it as control commands,
//! and the owner's device list is pushed to the sensors this host manages.

use super::{Node, Pending, err_ev, short};
use crate::ClientId;
use maarse_core::Address;
use maarse_core::companion::{Command, Event, Text, error_code};
use maarse_core::content;
use crate::sensors::Outcome;
use maarse_core::sensor::op;
use maarse_core::sensor::program::{OP_CALIB, OP_REPORT};
use maarse_core::sensor::server::OP_SEALED;
use std::sync::atomic::{AtomicI64, Ordering};

/// Seconds between two writes of the sensor history to disk.
const SAVE_EVERY: i64 = 60;
static LAST_SAVE: AtomicI64 = AtomicI64::new(0);
/// Bytes of a program in one command.
const CHUNK: usize = 180;

impl Node {
    pub(super) fn sensors_open(&mut self) {
        crate::sensors::STORE.lock().unwrap_or_else(|e| e.into_inner()).open(&self.data_dir);
        crate::sensors::open_catalog(&self.data_dir);
    }

    /// Writes the history now and then (and when asked to), takes the switches and numbers
    /// that were used in Home Assistant, and sends the output commands that people have
    /// asked for (see `Store::output_sends`).
    pub(super) fn sensors_tick(&mut self) {
        let now = crate::sensors::unix_now();
        let commands = self.ext.mqtt.as_mut().map(|m| m.take_commands()).unwrap_or_default();
        for (node, output, cmd) in commands {
            let done = {
                let mut store = crate::sensors::STORE.lock().unwrap_or_else(|e| e.into_inner());
                match cmd {
                    crate::mqtt::OutCommand::Switch(on) => store.output_switch(&node, output, on, now),
                    crate::mqtt::OutCommand::AutoOff(secs) => store.set_auto_off(&node, output, secs),
                }
            };
            match done {
                // The switch and the number show what is set now.
                Ok(()) => self.mqtt_sensor(&node, None),
                Err(e) => self.log(format!("MQTT: a command for sensor {} was not used: {e}", short(&node))),
            }
        }
        let sends = crate::sensors::STORE.lock().unwrap_or_else(|e| e.into_inner()).output_sends(now);
        for (node, output, on, secs) in sends {
            let Ok(data) = Text::from_slice(&maarse_core::sensor::set_output_data(output, on, secs)) else { continue };
            self.log(format!("sensor {}: output {output} {} ({})", short(&node), if on { "on" } else { "off" }, secs.map_or("usual time".to_string(), |s| format!("{s} s"))));
            self.command(0, Command::Sensor { req: 0, dest: node, op: op::SET_OUTPUT, data });
        }
        if now - LAST_SAVE.load(Ordering::Relaxed) >= SAVE_EVERY {
            LAST_SAVE.store(now, Ordering::Relaxed);
            crate::sensors::STORE.lock().unwrap_or_else(|e| e.into_inner()).save();
        }
    }

    /// A report or the calibration from a sensor node.
    pub(super) fn on_sensor(&mut self, from: Address, msg: &[u8]) {
        // Locked for its owner: kept for the owner, we cannot read it.
        if msg.first() == Some(&OP_SEALED) {
            return self.history_sensor_report(from, msg);
        }
        let now = crate::sensors::unix_now();
        let outcome = {
            let mut store = crate::sensors::STORE.lock().unwrap_or_else(|e| e.into_inner());
            match msg.first() {
                Some(&OP_REPORT) => store.report(from, msg, now),
                Some(&OP_CALIB) => store.calibration(from, msg, now),
                _ => Outcome::Nothing,
            }
        };
        match outcome {
            Outcome::Messages(list) => list.iter().for_each(|m| self.keep_sensor_message(from, m)),
            Outcome::NeedProgram => self.command(0, Command::Sensor { req: 0, dest: from, op: op::GET_RECIPE, data: Text::new() }),
            Outcome::Write(program) => {
                self.log(format!("sensor {}: sending its limits, now that its calibration is known", short(&from)));
                for (i, piece) in program.chunks(CHUNK).enumerate() {
                    let mut data = Text::new();
                    let _ = data.extend_from_slice(&((i * CHUNK) as u16).to_le_bytes());
                    let _ = data.extend_from_slice(&(program.len() as u16).to_le_bytes());
                    let _ = data.extend_from_slice(piece);
                    self.command(0, Command::Sensor { req: 0, dest: from, op: op::WRITE_RECIPE, data });
                }
            }
            Outcome::Nothing => {}
        }
    }

    /// Readings or an alarm, as the clients know them.
    pub(super) fn keep_sensor_message(&mut self, from: Address, msg: &[u8]) {
        let now = crate::sensors::unix_now();
        let (repeated, kept) = {
            let mut store = crate::sensors::STORE.lock().unwrap_or_else(|e| e.into_inner());
            (store.is_repeated_alarm(from, msg, now), store.ingest(from, msg, now))
        };
        // Seen before: no tone, nothing to MQTT and nothing to the apps a second time.
        if repeated {
            return;
        }
        if !kept {
            self.log(format!("sensor message from {} not kept (too many sensors, too many readings or not understood)", short(&from)));
            return;
        }
        if matches!(maarse_core::sensor::decode(msg), Some(maarse_core::sensor::Message::Alarm { raised: true, .. })) {
            crate::fwupdate::ring_radios(maarse_core::tones::kind::SENSOR);
        }
        self.mqtt_sensor(&from, Some(msg));
        if let Ok(data) = Text::from_slice(msg) {
            self.broadcast(&Event::Sensor { node: from, op: op::EV_MESSAGE, data });
        }
    }

    /// A reply from a sensor to a control command: shown to the clients as a
    /// sensor event from that node. Returns false if it is not one.
    pub(super) fn on_sensor_reply(&mut self, from: Address, frame: &[u8]) -> bool {
        match Event::decode(frame) {
            Ok(Event::Sensor { op, data, .. }) => {
                if op == op::EV_STATUS {
                    // The answer to a switch command: the sensor took it (error 0) or refused it.
                    if let Some(error) = data.first() {
                        self.log(format!("sensor {}: answered a command, error {error}", short(&from)));
                        crate::sensors::STORE.lock().unwrap_or_else(|e| e.into_inner()).output_acked(&from, *error);
                    }
                }
                if op == op::EV_RECIPE {
                    let read = crate::sensors::STORE.lock().unwrap_or_else(|e| e.into_inner()).program_piece(from, &data, crate::sensors::unix_now());
                    for m in read {
                        if let Ok(data) = Text::from_slice(&m) {
                            self.broadcast(&Event::Sensor { node: from, op: op::EV_MESSAGE, data });
                        }
                    }
                }
                self.broadcast(&Event::Sensor { node: from, op, data });
                true
            }
            _ => false,
        }
    }

    /// `Command::Sensor`: for the host itself (owner information for claiming
    /// a sensor over USB) or for a sensor far away (sent as a control command).
    pub(super) fn sensor_command(&mut self, id: ClientId, cmd: Command) -> Option<Command> {
        let Command::Sensor { req, dest, op: o, data } = cmd else { return Some(cmd) };
        if dest.0 != [0u8; 16] && dest != self.addr {
            // The sensor gets the command with an all-zero destination: it is for itself.
            let inner = Command::Sensor { req, dest: Address([0; 16]), op: o, data }.encode();
            let Ok(frame) = Text::from_slice(&inner[2..]) else {
                self.send_client(id, &err_ev(req, error_code::TOO_LARGE, "The command is too long"));
                return None;
            };
            return Some(Command::Remote { req, dest, frame });
        }
        match o {
            op::OWNER_INFO => match self.sensor_owner_info() {
                Some(info) => match Text::from_slice(&info) {
                    Ok(data) => self.send_client(id, &Event::Sensor { node: Address([0; 16]), op: op::EV_OWNER_INFO, data }),
                    Err(_) => self.send_client(id, &err_ev(req, error_code::TOO_LARGE, "The owner information is too long")),
                },
                None => self.send_client(
                    id,
                    &err_ev(req, error_code::BAD_FRAME, "Make an account first (Account and devices): sensors belong to a person"),
                ),
            },
            _ => self.send_client(id, &err_ev(req, error_code::BAD_FRAME, "That command is for a sensor node: choose which one")),
        }
        None
    }

    /// Sends this person's device list to every sensor the host has a setup
    /// for, so a device that was added or removed takes effect on the sensors.
    pub(super) fn sensors_push_list(&mut self, list_bytes: &[u8]) {
        let nodes = crate::sensors::STORE.lock().unwrap_or_else(|e| e.into_inner()).managed();
        let mut plain = vec![content::PERSON, content::person::LIST];
        plain.extend_from_slice(list_bytes);
        for n in nodes {
            let _ = self.send_sealed(n, &plain, Pending::Control);
        }
    }
}
