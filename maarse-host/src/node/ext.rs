//! Diagnostics (trace route, neighbours), sharing of position/telemetry and
//! the MQTT bridge. Kept out of node.rs so the main file only has a few hooks.

use super::{Node, token};
use crate::ClientId;
use crate::mqtt::Mqtt;
use maarse_core::Address;
use maarse_core::appdata::{self, Telemetry};
use maarse_core::companion::{Command, Event, Sharing, error_code, neighbor_events, stat, text};
use maarse_core::diag;
use std::collections::HashMap;

/// The role and person claim from a node's latest announce.
struct Kind {
    role: Option<u8>,
    person: Option<(Address, u8)>,
    hops: u8,
}

#[derive(Default)]
pub(super) struct Ext {
    /// Trace routes in progress: target -> (client, req).
    traces: HashMap<Address, (ClientId, u16)>,
    /// Trace routes that may only use one kind of link (the radio or the internet
    /// links): the target, the kind and when it was asked. See `Node::forced_only`.
    pub(super) forced: HashMap<Address, (super::Only, std::time::Instant)>,
    pub(super) sharing: Sharing,
    pub(super) mqtt: Option<Mqtt>,
    /// The APRS gateway (`--aprs-is`, `--aprs-kiss`).
    pub(super) aprs: Option<crate::aprs::Aprs>,
    /// Our display name (empty = none), stored in `name.txt`.
    pub(super) name: String,
    /// Display names heard in others' announces. Shown only; not proven.
    pub(super) names: HashMap<Address, (appdata::Name, u8)>,
    /// What kind of node others say they are, in their announces. Shown only; not proven.
    kinds: HashMap<Address, Kind>,
    /// Our site (antenna height, gain, power, owner), stored in `site.txt`;
    /// sent in announces while the height is set.
    pub(super) site: appdata::Site,
}

/// `site.txt`: "height_dm gain_hdb tx_dbm" on the first line, the owner on the second.
fn load_site(data_dir: &std::path::Path) -> appdata::Site {
    let s = super::datafiles::read_text(data_dir, "site.txt");
    let mut lines = s.lines();
    let v: Vec<i64> = lines.next().unwrap_or("").split_whitespace().filter_map(|x| x.parse().ok()).collect();
    match v[..] {
        [h, g, t] => appdata::Site {
            height_dm: h.clamp(0, u16::MAX as i64) as u16,
            gain_hdb: g.clamp(-128, 127) as i8,
            tx_dbm: t.clamp(-128, 127) as i8,
            owner: appdata::clean_owner(lines.next().unwrap_or("").as_bytes()),
        },
        _ => appdata::Site::default(),
    }
}

impl Ext {
    pub(super) fn load(data_dir: &std::path::Path, mqtt: Option<Mqtt>) -> Self {
        let s = super::datafiles::read_text(data_dir, "sharing.txt");
        let v: Vec<i64> = s.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        let sharing = match v[..] {
            [p, lat, lon, t, ref rest @ ..] => Sharing {
                precision: (p as u8).min(3),
                lat_e7: lat as i32,
                lon_e7: lon as i32,
                telemetry: t != 0,
                moves: rest.first().is_some_and(|m| *m != 0),
                carry: rest.get(1).is_some_and(|c| *c != 0),
            },
            _ => Sharing::default(),
        };
        let name = appdata::clean_name(super::datafiles::read_text(data_dir, "name.txt").as_bytes())
            .map(|n| String::from_utf8_lossy(&n).into_owned())
            .unwrap_or_default();
        Ext { traces: HashMap::new(), forced: HashMap::new(), sharing, mqtt, aprs: None, name, names: HashMap::new(), kinds: HashMap::new(), site: load_site(data_dir) }
    }
}

impl Node {
    /// App data for our announce (mailbox, FS, optionally position and telemetry).
    pub(super) fn app_data(&self) -> Vec<u8> {
        let s = &self.ext.sharing;
        let tel = s.telemetry.then(|| Telemetry {
            battery_mv: 0,
            ext_power: true,
            energy: maarse_core::Energy::Full as u8,
            uptime_s: self.start.elapsed().as_secs() as u32,
            temp_dc: None,
        });
        let name = (!self.ext.name.is_empty()).then_some(self.ext.name.as_bytes());
        let mut v = appdata::build(self.my_postbox.as_ref(), true, s.position(), tel.as_ref(), name);
        let flags = if self.router.hears_repeater(self.now_ms()) { appdata::ROLE_HEARS_REPEATER } else { 0 };
        appdata::push_role(&mut v, self.router.role.as_u8(), flags);
        // Pages: announced on every announce while pages/index.mu exists.
        let pages = if self.pages_on() && super::pages::find_page(&self.data_dir.join("pages"), "index").is_some() { appdata::CAP_PAGES } else { 0 };
        appdata::push_caps(&mut v, appdata::MY_CAPS | appdata::CAP_SEQ | appdata::CAP_CALL_DG | appdata::CAP_FILE_PULL | pages);
        self.person_app_data(&mut v);
        appdata::push_site(&mut v, &self.ext.site);
        v.to_vec()
    }

    /// Checks the backbone DHT in a thread (see `dht::doctor`) and sends the report to the client.
    fn dht_check(&mut self, id: ClientId, req: u16) {
        use crate::dht;
        let Some(tx) = self.tx.clone() else { return };
        let me = self.addr;
        let public = self.dht.public_ep.clone();
        let seeds = self.dht.seeds.len();
        let table = self.dht.table.all();
        // What others should be able to find through us: ourselves if we are public, and what we have published.
        let mut targets: Vec<Address> = Vec::new();
        if public.is_some() {
            targets.push(me);
        }
        let now = std::time::Instant::now();
        targets.extend(self.dht.heard.iter().filter(|(a, h)| **a != me && h.published.is_some() && h.alive(now)).map(|(a, _)| *a).take(3));
        let identity = self.identity.clone();
        let configured = self.dht.allowed_endpoints.clone();
        std::thread::spawn(move || {
            let ask = |c: &dht::Contact, r: &dht::Req| dht::rpc(c, &configured, &identity, public.as_deref(), r, true);
            let lines = dht::doctor(&me, seeds, public.as_deref(), &table, &targets, ask);
            let _ = tx.send(super::In::DhtCheckDone { client: id, req, lines });
        });
    }

    /// One trace probe straight to `dest` over our own radios (`TraceRoute` with `via` 3): no route is
    /// searched for, used or forgotten, and nothing goes over the internet or a trunk.
    fn probe_direct(&mut self, id: ClientId, req: u16, dest: Address) {
        if !self.links.values().any(|(n, _)| super::quiet::local_radio(n)) {
            self.send_client(id, &super::err_ev(req, error_code::UNKNOWN_DEST, "This node has no radio to trace over"));
            return;
        }
        self.ext.traces.insert(dest, (id, req));
        let now = self.now_ms();
        for action in self.router.send_trace_direct(dest, token(), now) {
            if let maarse_core::router::Action::Transmit { packet, .. } = action {
                self.send_links_only(&packet, super::Only::LocalRadio);
            }
        }
        self.send_client(id, &Event::Sent { req, msg_id: 0 });
    }

    /// Commands for diagnostics and sharing. Returns the command if it
    /// does not belong here.
    pub(super) fn ext_command(&mut self, id: ClientId, cmd: Command) -> Option<Command> {
        match cmd {
            Command::TraceRoute { req, dest, via } => {
                if dest == self.addr {
                    self.send_client(id, &super::err_ev(req, error_code::UNKNOWN_DEST, "That is ourselves"));
                    return None;
                }
                if via == maarse_core::companion::TRACE_DIRECT {
                    self.probe_direct(id, req, dest);
                    return None;
                }
                let only = match via {
                    1 => Some(super::Only::Radio),
                    2 => Some(super::Only::Backbone),
                    _ => None,
                };
                if let Some(only) = only {
                    // Needs a link of that kind; the old route may use the other kind, so look for a new one.
                    let wanted = only == super::Only::Backbone;
                    let have = self
                        .links
                        .iter()
                        .any(|(_, (n, _))| crate::extra_links::is_backbone(n) == wanted && !n.starts_with("trunk "));
                    if !have {
                        let what = if wanted { "This node has no internet link to trace over" } else { "This node has no radio to trace over" };
                        self.send_client(id, &super::err_ev(req, error_code::UNKNOWN_DEST, what));
                        return None;
                    }
                    self.router.forget_route(&dest);
                    self.ext.forced.insert(dest, (only, std::time::Instant::now()));
                } else {
                    self.ext.forced.remove(&dest);
                }
                self.ext.traces.insert(dest, (id, req));
                let now = self.now_ms();
                let actions = self.router.send_trace(dest, token(), now);
                self.apply(actions.into_iter().collect());
                self.send_client(id, &Event::Sent { req, msg_id: 0 });
            }
            Command::DhtCheck { req } => self.dht_check(id, req),
            Command::GetNeighbors => {
                for ev in neighbor_events(&self.router.neighbors, self.now_ms()) {
                    self.send_client(id, &ev);
                }
            }
            Command::Scan { alias } => {
                self.client_scan = Some(std::time::Instant::now());
                let sent = self.scan(alias);
                let radio = if sent { self.scan_radio() } else { None };
                self.send_client(id, &Event::ScanStarted { sent, radio });
            }
            Command::GetSharing => self.send_client(id, &Event::Sharing(self.ext.sharing)),
            Command::SetSharing(s) => {
                self.ext.sharing = s;
                super::datafiles::write(
                    &self.data_dir,
                    "sharing.txt",
                    &format!("{} {} {} {} {} {}\n", s.precision, s.lat_e7, s.lon_e7, s.telemetry as u8, s.moves as u8, s.carry as u8),
                );
                self.mobile_step();
                self.broadcast(&Event::Sharing(s));
                // The change shows in the next announce; send one now.
                self.announce();
                if s.precision > 0 {
                    self.moved_to(s.lat_e7, s.lon_e7);
                }
            }
            Command::GetName => self.send_client(id, &Event::Name { name: text(self.ext.name.as_bytes()) }),
            Command::GetSite => self.send_client(id, &Event::Site(self.ext.site.clone())),
            Command::SetSite(site) => {
                self.ext.site = site;
                let s = &self.ext.site;
                super::datafiles::write(
                    &self.data_dir,
                    "site.txt",
                    &format!("{} {} {}\n{}\n", s.height_dm, s.gain_hdb, s.tx_dbm, String::from_utf8_lossy(&s.owner)),
                );
                self.broadcast(&Event::Site(self.ext.site.clone()));
                self.announce();
            }
            Command::SetName { name } => {
                self.ext.name = appdata::clean_name(&name)
                    .map(|n| String::from_utf8_lossy(&n).into_owned())
                    .unwrap_or_default();
                super::datafiles::write(&self.data_dir, "name.txt", &format!("{}\n", self.ext.name));
                self.broadcast(&Event::Name { name: text(self.ext.name.as_bytes()) });
                self.announce();
            }
            other => return Some(other),
        }
        None
    }

    /// Reply to a trace route.
    pub(super) fn on_trace(&mut self, dest: Address, payload: &[u8]) {
        let Some(r) = diag::parse_response(payload) else { return };
        let Some((client, req)) = self.ext.traces.remove(&dest) else { return };
        let ev = Event::TraceResult {
            req,
            dest,
            path: r.path.iter().copied().collect(),
            out: r.out.iter().copied().collect(),
            back: r.back.iter().copied().collect(),
        };
        self.send_client(client, &ev);
    }

    /// Position and telemetry from a verified announce.
    pub(super) fn on_app_data(&mut self, from: Address, hops: u8, app_data: &[u8]) {
        let a = appdata::parse(app_data);
        self.mailkeys.set_capable(from, a.caps2 & appdata::CAP2_MAILKEY != 0);
        if a.caps2 & appdata::CAP2_SIGNED_ACK != 0 {
            if self.signs.len() >= 20_000 {
                self.signs.clear();
            }
            self.signs.insert(from);
        } else {
            self.signs.remove(&from);
        }
        if a.caps2 & appdata::CAP2_FILE_CONFIRM != 0 {
            if self.file_confirmers.len() >= 20_000 {
                self.file_confirmers.clear();
            }
            self.file_confirmers.insert(from);
        } else {
            self.file_confirmers.remove(&from);
        }
        if let Some(c) = a.caps
            && self.caps.insert(from, c) != Some(c)
        {
            self.save_caps();
        }
        if hops == 0
            && let Some(role) = a.role.and_then(maarse_core::router::Role::from_u8)
        {
            let now = self.now_ms();
            let hears = a.role_flags.map(|f| f & appdata::ROLE_HEARS_REPEATER != 0);
            self.router.note_role(from.path_id(), role, hears, 0, 0, now);
        }
        match &a.name {
            Some(n) => {
                self.ext.names.insert(from, (n.clone(), hops));
            }
            None => {
                self.ext.names.remove(&from);
            }
        }
        if a.role.is_some() || a.person.is_some() {
            self.ext.kinds.insert(from, Kind { role: a.role, person: a.person, hops });
        } else {
            self.ext.kinds.remove(&from);
        }
        let pages = a.caps.is_some_and(|c| c & appdata::CAP_PAGES != 0);
        if a.position.is_none() && a.telemetry.is_none() && a.name.is_none() && !pages && a.role.is_none() && a.person.is_none() {
            return;
        }
        self.broadcast(&Event::NodeInfo {
            addr: from,
            hops,
            position: a.position,
            telemetry: a.telemetry,
            name: a.name.clone(),
            caps: a.caps,
            role: a.role,
            person: a.person,
        });
        if let Some(m) = self.ext.mqtt.as_mut() {
            if let Some(t) = &a.telemetry {
                m.telemetry(&from, hops, t);
            }
            if let Some(p) = &a.position {
                m.position(&from, hops, p);
            }
        }
        if let (Some(g), Some(p)) = (self.ext.aprs.as_mut(), &a.position) {
            let name = a.name.as_ref().map(|n| String::from_utf8_lossy(n).into_owned()).unwrap_or_default();
            g.position(self.start.elapsed().as_millis() as u64, &crate::mqtt::hex(&from), &name, p);
        }
    }

    /// Tells MQTT (Home Assistant) the state of a sensor node, and its alarm if `msg` is one.
    pub(super) fn mqtt_sensor(&mut self, from: &Address, msg: Option<&[u8]>) {
        if self.ext.mqtt.is_none() {
            return;
        }
        let (view, alarm) = {
            let store = crate::sensors::STORE.lock().unwrap_or_else(|e| e.into_inner());
            (store.view(from), msg.and_then(|m| crate::sensors::Store::alarm_event(m, crate::sensors::unix_now())))
        };
        if let (Some(m), Some(v)) = (self.ext.mqtt.as_mut(), view) {
            m.sensor(&v);
            if let Some(a) = alarm {
                m.sensor_alarm(from, &a);
            }
        }
    }

    /// The channel the APRS gateway serves, if `channel` is it.
    fn is_aprs_channel(&self, channel: &Address) -> bool {
        let Some(want) = self.ext.aprs.as_ref().and_then(|a| a.channel_name()) else { return false };
        self.channels.get(channel).is_some_and(|(n, _)| n.trim_start_matches('#').eq_ignore_ascii_case(want.trim_start_matches('#')))
    }

    /// Text in the APRS channel that starts with `@CALL ` goes on to that APRS station.
    pub(super) fn aprs_outbound(&mut self, channel: &Address, text: &[u8]) {
        if self.is_aprs_channel(channel)
            && let Some(a) = self.ext.aprs.as_mut()
        {
            a.outbound(&String::from_utf8_lossy(text));
        }
    }

    /// A packet from APRS: a message for the gateway's callsign goes into the APRS channel.
    pub(super) fn on_aprs(&mut self, pkt: maarse_hostrules::aprs::Packet) {
        let Some(a) = self.ext.aprs.as_mut() else { return };
        // Position packets only feed the map layer; nothing is sent because of them.
        crate::aprs::note_station(&pkt);
        let Some((from, msg)) = a.inbound(&pkt) else { return };
        let Some(want) = a.channel_name().map(str::to_string) else {
            return self.log(format!("APRS message from {from} dropped: no APRS channel is set"));
        };
        let found = self.channels.iter().find(|(_, (n, _))| n.trim_start_matches('#').eq_ignore_ascii_case(want.trim_start_matches('#'))).map(|(a, _)| *a);
        let Some(channel) = found else {
            return self.log(format!("APRS message from {from} dropped: this node is not in the channel {want}"));
        };
        self.log(format!("APRS message from {from} into {want}"));
        let shown = format!("[APRS {from}] {msg}");
        self.command(0, Command::SendChannel { req: 0, channel, text: text(shown.as_bytes()) });
    }

    pub(super) fn mqtt_channel(&self, channel: &Address, from: &Address, hops: u8, text: &[u8]) {
        if let Some(m) = &self.ext.mqtt {
            let name = self.channels.get(channel).map_or("?", |(n, _)| n.as_str());
            m.channel(name, from, hops, &String::from_utf8_lossy(text));
        }
    }

    /// A host has mains power as far as it knows. With an attached radio that
    /// measures its own battery, the radio's word counts: its key must not be
    /// hidden behind ours, or the app shows "on power" for a radio on battery.
    pub(super) fn leave_power_to_radio(items: &mut Vec<(u8, i32)>, radio: &[(u8, i32)]) {
        if radio.iter().any(|(k, _)| *k == stat::BATTERY_MV) {
            items.retain(|(k, _)| *k != stat::EXT_POWER);
        }
    }

    pub(super) fn ext_stats(&self, items: &mut Vec<(u8, i32)>) {
        items.push((stat::NEIGHBORS, self.router.neighbors.len() as i32));
        items.push((stat::POSITION_PRECISION, self.ext.sharing.precision as i32));
        items.push((stat::ENERGY, self.router.energy as i32));
        items.push((stat::EXT_POWER, 1));
    }

    /// Known display names, roles and person claims for a client that has just connected.
    pub(super) fn send_known_nodes(&self, id: ClientId) {
        let only_kinds = self.ext.kinds.keys().filter(|a| !self.ext.names.contains_key(*a));
        for addr in self.ext.names.keys().chain(only_kinds) {
            let name = self.ext.names.get(addr);
            let kind = self.ext.kinds.get(addr);
            let ev = Event::NodeInfo {
                addr: *addr,
                hops: name.map(|n| n.1).or(kind.map(|k| k.hops)).unwrap_or(0),
                position: None,
                telemetry: None,
                name: name.map(|n| n.0.clone()),
                caps: None,
                role: kind.and_then(|k| k.role),
                person: kind.and_then(|k| k.person),
            };
            self.send_client(id, &ev);
        }
    }
}
