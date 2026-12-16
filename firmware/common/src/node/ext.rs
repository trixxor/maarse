//! Diagnostics (trace route, neighbours, noise floor), battery/energy-driven routing
//! and sharing of position/telemetry. Kept out of node.rs, so the main file
//! only has a few hooks.

use super::{FwNode, Settings, emit, err, log, now_ms};
use crate::{gps, power};
use core::sync::atomic::Ordering::Relaxed;
use embassy_time::{Duration, Instant};
use maarse_core::appdata::{self, AppBuf, Telemetry};
use maarse_core::companion::{Command, Event, Sharing, Stats, error_code, neighbor_events, stat, text};
use maarse_core::{Address, Energy, battery, diag};
use rand_core::{CryptoRng, RngCore};

/// How often the energy status is updated from the battery measurement.
const POWER_EVERY: Duration = Duration::from_secs(power::SAMPLE_EVERY_S);

pub(super) struct Ext {
    pub(super) sharing: Sharing,
    /// Our display name (empty = none).
    pub(super) name: appdata::Name,
    /// Our site (antenna height, gain, owner); sent in announces while set.
    pub(super) site: appdata::Site,
    /// Trace routes in progress: target -> req.
    traces: heapless::Vec<(Address, u16), 4>,
    pub(super) next_power: Instant,
    /// How the battery has fallen since it last had power.
    trend: battery::Trend,
}

impl Ext {
    pub(super) fn new() -> Self {
        Ext {
            sharing: Sharing::default(),
            name: appdata::Name::new(),
            site: appdata::Site::default(),
            traces: heapless::Vec::new(),
            next_power: Instant::now() + Duration::from_secs(5),
            trend: battery::Trend::default(),
        }
    }
}

impl<R: RngCore + CryptoRng, S: Settings> FwNode<R, S> {
    /// The position to share (rounded as chosen under sharing). A recent GPS fix wins over
    /// the stored position; it is not saved, so a board without GPS is not affected.
    pub(super) fn shared_position(&self) -> Option<appdata::Position> {
        let mut s = self.ext.sharing;
        if let Some((lat, lon)) = crate::gps::fix() {
            s.lat_e7 = lat;
            s.lon_e7 = lon;
        }
        s.position()
    }

    pub(super) fn app_data(&self) -> AppBuf {
        let s = &self.ext.sharing;
        let tel = s.telemetry.then(|| Telemetry {
            battery_mv: power::BATTERY_MV.load(Relaxed).min(u16::MAX as u32) as u16,
            ext_power: power::EXT_POWER.load(Relaxed) == 1,
            energy: self.router.energy as u8,
            uptime_s: self.started.elapsed().as_secs() as u32,
            temp_dc: power::temperature_dc(),
        });
        let name = (!self.ext.name.is_empty()).then_some(&self.ext.name[..]);
        // Name our home post office, so senders' offices can find our mail.
        let home = self.home_po.and_then(|h| h.1);
        let mut v = appdata::build(home.as_ref(), true, self.shared_position(), tel.as_ref(), name);
        let flags = if self.router.hears_repeater(now_ms()) { appdata::ROLE_HEARS_REPEATER } else { 0 }
            | if self.router.mobile { appdata::ROLE_MOBILE } else { 0 };
        appdata::push_role_bridge(&mut v, self.router.role.as_u8(), flags, self.router.chosen_bridge(now_ms()));
        appdata::push_caps(&mut v, appdata::MY_CAPS);
        // The site carries the radio's own transmit power.
        let site = appdata::Site { tx_dbm: self.radio.tx_power_dbm, ..self.ext.site.clone() };
        appdata::push_site(&mut v, &site);
        v
    }

    /// Updates the energy status from the battery (called from `on_timer`).
    pub(super) fn power_tick(&mut self) {
        if Instant::now() < self.ext.next_power {
            return;
        }
        self.ext.next_power = Instant::now() + POWER_EVERY;
        let mv = power::BATTERY_MV.load(Relaxed).min(u16::MAX as u32) as u16;
        let ext = power::EXT_POWER.load(Relaxed) == 1;
        self.ext.trend.add((Instant::now().as_secs() / 60) as u32, mv, ext);
        let old = self.router.energy;
        let new = battery::energy_for(mv, ext, old);
        if new != old {
            self.router.energy = new;
            log(match new {
                Energy::Full => "Energy: full",
                Energy::Ok => "Energy: ok",
                Energy::Low => "Energy: low - only forwarding direct messages",
                Energy::Critical => "Energy: critical - forwarding nothing",
            });
        }
    }

    /// Commands for diagnostics and sharing. Returns the command if it
    /// does not belong here.
    pub(super) fn ext_command(&mut self, cmd: Command) -> Option<Command> {
        match cmd {
            Command::TraceRoute { req, dest, via } => {
                if dest == self.addr {
                    err(req, error_code::UNKNOWN_DEST, "That is ourselves");
                    return None;
                }
                if self.ext.traces.is_full() {
                    self.ext.traces.remove(0);
                }
                self.ext.traces.retain(|t| t.0 != dest);
                let _ = self.ext.traces.push((dest, req));
                let mut token = [0u8; 16];
                self.rng.fill_bytes(&mut token);
                let actions = if via == maarse_core::companion::TRACE_DIRECT {
                    self.router.send_trace_direct(dest, token, now_ms())
                } else {
                    self.router.send_trace(dest, token, now_ms())
                };
                self.apply(actions);
                emit(&Event::Sent { req, msg_id: 0 });
            }
            Command::GetNeighbors => {
                for ev in neighbor_events(&self.router.neighbors, now_ms()) {
                    emit(&ev);
                }
            }
            Command::Scan { alias } => {
                self.client_scan = Some(Instant::now());
                let actions = match alias {
                    Some(alias) => self.router.scan_as(alias, now_ms()),
                    None => self.router.scan(now_ms()),
                };
                let sent = !actions.is_empty();
                emit(&Event::ScanStarted { sent, radio: sent.then_some(self.radio) });
                self.apply(actions);
            }
            Command::GetSharing => emit(&Event::Sharing(self.ext.sharing)),
            Command::SetSharing(s) => {
                self.ext.sharing = s;
                self.settings.save_sharing(&s);
                self.mobile_step();
                emit(&Event::Sharing(s));
                log("Sharing saved; shown in the next announce");
            }
            Command::GetName => emit(&Event::Name { name: text(&self.ext.name) }),
            Command::GetSite => emit(&Event::Site(appdata::Site { tx_dbm: self.radio.tx_power_dbm, ..self.ext.site.clone() })),
            Command::SetSite(site) => {
                self.ext.site = site;
                self.settings.save_site(&self.ext.site);
                emit(&Event::Site(appdata::Site { tx_dbm: self.radio.tx_power_dbm, ..self.ext.site.clone() }));
                log("Site saved; shown in the next announce");
            }
            Command::SetName { name } => {
                self.ext.name = appdata::clean_name(&name).unwrap_or_default();
                self.settings.save_name(&self.ext.name);
                emit(&Event::Name { name: text(&self.ext.name) });
                log("Name saved; shown in the next announce");
            }
            other => return Some(other),
        }
        None
    }

    pub(super) fn on_trace(&mut self, dest: Address, payload: &[u8]) {
        let Some(r) = diag::parse_response(payload) else { return };
        let Some(i) = self.ext.traces.iter().position(|t| t.0 == dest) else { return };
        let (_, req) = self.ext.traces.remove(i);
        emit(&Event::TraceResult {
            req,
            dest,
            path: r.path.iter().copied().collect(),
            out: r.out.iter().copied().collect(),
            back: r.back.iter().copied().collect(),
        });
    }

    pub(super) fn on_app_data(&mut self, from: Address, hops: u8, app_data: &[u8]) {
        let a = appdata::parse(app_data);
        let role = a.role.and_then(maarse_core::router::Role::from_u8);
        let hears = a.role_flags.map(|f| f & appdata::ROLE_HEARS_REPEATER != 0);
        if hops == 0
            && let Some(role) = role
        {
            self.router.note_role(from.path_id(), role, hears, 0, 0, now_ms());
            self.router.neighbors.set_bridge_choice(from.path_id(), a.role_bridge);
        }
        if let Some(f) = a.role_flags {
            self.router.note_mobile(from, f & appdata::ROLE_MOBILE != 0, now_ms());
        }
        self.mailkeys.set_capable(from, a.caps2 & appdata::CAP2_MAILKEY != 0);
        self.files.set_confirmer(from, a.caps2 & appdata::CAP2_FILE_CONFIRM != 0);
        if let Some(c) = a.caps {
            if self.caps.insert(from, c).is_err() {
                if let Some(k) = self.caps.keys().next().copied() {
                    self.caps.remove(&k);
                }
                let _ = self.caps.insert(from, c);
            }
        }
        if let Some(h) = hears {
            // Who has no coverage (boundary mode), and which edge bridges
            // are around (for our own choice of bridge).
            self.router.note_coverage(from, h);
            if h && role == Some(maarse_core::router::Role::Relay) {
                self.router.note_bridge(from.path_id(), hops, now_ms());
            }
        }
        let pages = a.caps.is_some_and(|c| c & maarse_core::appdata::CAP_PAGES != 0);
        if a.position.is_some() || a.telemetry.is_some() || a.name.is_some() || pages || a.role.is_some() || a.person.is_some() {
            emit(&Event::NodeInfo { addr: from, hops, position: a.position, telemetry: a.telemetry, name: a.name, caps: a.caps, role: a.role, person: a.person });
        }
    }

    /// Battery and power. Kept apart so it can lead the first status frame: over the air a full status takes
    /// several replies, and a remote administrator must have the battery even if a later one is lost.
    pub(super) fn power_stats(&self, items: &mut Stats) {
        let mut put = |k: u8, v: i32| {
            let _ = items.push((k, v));
        };
        let mv = power::BATTERY_MV.load(Relaxed);
        if mv > 0 {
            put(stat::BATTERY_MV, mv as i32);
            put(stat::BATTERY_PERCENT, battery::percent(mv.min(u16::MAX as u32) as u16) as i32);
        }
        put(stat::EXT_POWER, power::EXT_POWER.load(Relaxed));
        put(stat::ENERGY, self.router.energy as i32);
    }

    pub(super) fn ext_stats(&self, items: &mut Stats) {
        let mut put = |k: u8, v: i32| {
            let _ = items.push((k, v));
        };
        for (k, a) in [
            (stat::STACK_FREE, &crate::bus::STACK_FREE),
            (stat::HEAP_FREE, &crate::bus::HEAP_FREE),
            (stat::HEAP_MIN_FREE, &crate::bus::HEAP_MIN_FREE),
            (stat::CRASHES, &crate::bus::CRASHES),
            (stat::PANIC_LINE, &crate::bus::PANIC_LINE),
            (stat::PANIC_FILE, &crate::bus::PANIC_FILE),
        ] {
            let v = a.load(Relaxed);
            if v > 0 {
                put(k, v as i32);
            }
        }
        if let Some(t) = power::temperature_dc() {
            put(stat::TEMPERATURE_DC, t as i32);
        }
        if let Some(n) = power::noise_floor() {
            put(stat::NOISE_FLOOR_DBM, n);
        }
        put(stat::NEIGHBORS, self.router.neighbors.len() as i32);
        put(stat::POSITION_PRECISION, self.ext.sharing.precision as i32);
    }

    /// Time left on the battery and what draws current. Only for a board whose
    /// battery size is known (the WisMesh Tag).
    pub(super) fn battery_stats(&self, items: &mut Stats) {
        let capacity = power::CAPACITY_MAH.load(Relaxed);
        if capacity == 0 {
            return;
        }
        let gps = if gps::HAS_MODULE.load(Relaxed) && gps::WANTED.load(Relaxed) { power::GPS_MA_X10.load(Relaxed) } else { 0 };
        let draw = battery::Draw::new(
            power::BASE_MA_X10.load(Relaxed),
            power::RX_MA_X10.load(Relaxed),
            power::tx_ma_x10(self.radio.tx_power_dbm),
            gps,
            crate::bus::RSTATS.airtime_ms.load(Relaxed) as u64,
            self.started.elapsed().as_millis(),
        );
        let mv = power::BATTERY_MV.load(Relaxed).min(u16::MAX as u32) as u16;
        let ext = power::EXT_POWER.load(Relaxed) == 1;
        let (what, minutes) = battery::time_left(mv, ext, &self.ext.trend, capacity, &draw);
        let mut put = |k: u8, v: u32| {
            let _ = items.push((k, v.min(i32::MAX as u32) as i32));
        };
        put(stat::BATTERY_BASIS, what as u32);
        if let Some(m) = minutes {
            put(stat::BATTERY_LEFT_MIN, m);
        }
        if what == battery::basis::MEASURED
            && let Some(f) = self.ext.trend.fall_per_hour()
        {
            put(stat::BATTERY_FALL, f);
        }
        put(stat::DRAW_BASE, draw.base);
        put(stat::DRAW_LISTEN, draw.listen);
        put(stat::DRAW_SEND, draw.send);
        put(stat::DRAW_GPS, draw.gps);
    }

    /// GPS, Bluetooth and USB: what the status page needs to tell whether each one works.
    pub(super) fn link_stats(&self, items: &mut Stats) {
        let mut put = |k: u8, v: i32| {
            let _ = items.push((k, v));
        };
        let now = Instant::now().as_secs() as u32;
        // Only a board with a GPS module reports it: the others never switch it on.
        if gps::HAS_MODULE.load(Relaxed) {
            put(stat::GPS_STATE, gps::state() as i32);
            if gps::WANTED.load(Relaxed) {
                let sats = gps::SATS.load(Relaxed);
                if sats != gps::NO_DATA {
                    put(stat::GPS_SATS, sats as i32);
                }
                let view = gps::SATS_VIEW.load(Relaxed);
                if view != gps::NO_DATA {
                    put(stat::GPS_SATS_VIEW, view as i32);
                }
                put(stat::GPS_BYTES, gps::BYTES.load(Relaxed) as i32);
                let at = gps::FIX_AT_S.load(Relaxed);
                if at != 0 {
                    put(stat::GPS_FIX_AGE_S, now.saturating_sub(at) as i32);
                }
            }
        }
        let ble = if crate::bus::BLE_CONNECTED.load(Relaxed) {
            2
        } else if crate::bus::BLE_ACTIVE.load(Relaxed) {
            1
        } else {
            0
        };
        put(stat::BLE_STATE, ble);
        put(stat::BLE_BYTES_IN, crate::bus::BLE_BYTES_IN.load(Relaxed) as i32);
        put(stat::BLE_BYTES_OUT, crate::bus::BLE_BYTES_OUT.load(Relaxed) as i32);
        put(stat::USB_BYTES_IN, crate::bus::USB_BYTES_IN.load(Relaxed) as i32);
        put(stat::USB_BYTES_OUT, crate::bus::USB_BYTES_OUT.load(Relaxed) as i32);
        let usb = crate::bus::USB_LAST_RX.load(Relaxed);
        if usb != 0 {
            put(stat::USB_IDLE_S, now.saturating_sub(usb) as i32);
        }
    }

    /// Only for a directly attached companion: our own GPS position, for the map.
    /// The neighbours for a remote administrator: the 8 heard most recently, in one frame (small airtime). Out of line
    /// so the command handler's stack frame does not grow.
    #[inline(never)]
    pub(super) fn remote_neighbors(&self) -> Event {
        let now = now_ms();
        let items = self.router.neighbors.sorted().iter().take(8).map(|n| maarse_core::companion::NeighborInfo::from_neighbor(n, now)).collect();
        Event::Neighbors { part: 0, last: true, items }
    }

    pub(super) fn local_stats(&self) -> Stats {
        let mut items = Stats::new();
        if let Some((lat, lon)) = gps::fix() {
            let _ = items.push((stat::GPS_LAT_E7, lat));
            let _ = items.push((stat::GPS_LON_E7, lon));
        }
        items
    }
}
