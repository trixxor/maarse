//! The war driving requests: `/api/public/wardriving/` for contributors and readers, and what the dashboard asks
//! for. `web.rs` reads the request and sends the answer; the rules are here and in [`super::store`].

use super::store::{ANTENNAS, PLACEMENTS, Point, RADII, Refusal, Store, parse_id};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::path::Path;
use std::sync::Mutex;

/// The start of every public war driving request.
pub const PREFIX: &str = "/api/public/wardriving/";
/// The largest request body.
pub const MAX_BODY: usize = 128 * 1024;
/// The most points in one batch.
const MAX_BATCH: usize = 500;
/// About the most own points in one answer.
const MINE_PAGE: usize = 5000;
const REQUESTS_PER_MINUTE: u32 = 120;
const REGISTRATIONS_PER_DAY: u32 = 10;
/// When this many addresses are remembered, those with nothing left to limit are forgotten.
const ADDRESSES_KEPT: usize = 10_000;
const MINUTE_MS: u64 = 60_000;
const DAY_MS: u64 = 86_400_000;

const JSON: &str = "application/json; charset=utf-8";
const CSV: &str = "text/csv; charset=utf-8";
const OK: &str = "200 OK";
const BAD_REQUEST: &str = "400 Bad Request";
const NOT_FOUND: &str = "404 Not Found";
const TOO_LARGE: &str = "413 Payload Too Large";
const TOO_MANY: &str = "429 Too Many Requests";
const SERVER_ERROR: &str = "500 Internal Server Error";

/// Status line, content type and body.
pub type Reply = (&'static str, &'static str, Vec<u8>);

fn ok(body: Value) -> Reply {
    (OK, JSON, body.to_string().into_bytes())
}

pub fn error(status: &'static str, text: &str) -> Reply {
    (status, JSON, json!({ "error": text }).to_string().into_bytes())
}

fn refused(refusal: Refusal) -> Reply {
    let (status, text) = match refusal {
        Refusal::UnknownKey => ("401 Unauthorized", "wrong or missing key"),
        Refusal::Blocked => ("403 Forbidden", "this contributor is blocked"),
        Refusal::NicknameTaken => ("409 Conflict", "nickname taken"),
        Refusal::BadNickname => (BAD_REQUEST, "a nickname is 3 to 20 letters, digits, spaces, - _ or . with no space first or last"),
        Refusal::TooMany => (TOO_LARGE, "at most 500 points in a batch"),
        Refusal::StorageFull => ("507 Insufficient Storage", "the server's war driving storage is full"),
        Refusal::Disk => (SERVER_ERROR, "the server could not read or write its war driving data"),
    };
    error(status, text)
}

/// What one client address has done lately.
#[derive(Default)]
struct Seen {
    minute: u64,
    requests: u32,
    day: u64,
    registrations: u32,
}

#[derive(Default)]
struct Limits {
    seen: HashMap<IpAddr, Seen>,
    pruned: u64,
}

impl Limits {
    /// A customer usually has a whole IPv6 /64, so that counts as one address.
    fn counted_as(address: IpAddr) -> IpAddr {
        match address.to_canonical() {
            IpAddr::V6(v6) => IpAddr::V6(Ipv6Addr::from(u128::from(v6) & (u128::MAX << 64))),
            v4 => v4,
        }
    }

    /// The entry of an address, moved on to the present minute and day.
    fn entry(&mut self, address: IpAddr, now_ms: u64) -> &mut Seen {
        let (minute, day) = (now_ms / MINUTE_MS, now_ms / DAY_MS);
        if self.seen.len() >= ADDRESSES_KEPT && self.pruned != minute {
            self.pruned = minute;
            self.seen.retain(|_, s| s.minute == minute || (s.day == day && s.registrations > 0));
        }
        let seen = self.seen.entry(Self::counted_as(address)).or_default();
        if seen.minute != minute {
            (seen.minute, seen.requests) = (minute, 0);
        }
        if seen.day != day {
            (seen.day, seen.registrations) = (day, 0);
        }
        seen
    }
}

/// The value of a query parameter, decoded.
fn parameter(query: &str, name: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        (key == name).then(|| crate::web::url_decode(value))
    })
}

/// The body of a nickname request: `{"nickname": null | string}`.
fn nickname(body: &[u8]) -> Option<Option<String>> {
    match serde_json::from_slice::<Value>(body).ok()?.as_object_mut()?.remove("nickname")? {
        Value::Null => Some(None),
        Value::String(name) => Some(Some(name)),
        _ => None,
    }
}

const NICKNAME_BODY: &str = "send JSON with a nickname (a text or null)";

/// The state of a server's war driving.
pub struct Service {
    store: Store,
    accept_uploads: bool,
    limits: Limits,
}

impl Service {
    pub fn new(store: Store, accept_uploads: bool) -> Self {
        Service { store, accept_uploads, limits: Limits::default() }
    }

    #[cfg(test)]
    pub fn store(&mut self) -> &mut Store {
        &mut self.store
    }

    /// Answers a request below [`PREFIX`]. `client` is the address the limits count it on.
    pub fn handle(&mut self, method: &str, target: &str, auth: Option<&str>, body: &[u8], client: IpAddr, now_ms: u64) -> Reply {
        let seen = self.limits.entry(client, now_ms);
        seen.requests = seen.requests.saturating_add(1);
        if seen.requests > REQUESTS_PER_MINUTE {
            return error(TOO_MANY, "too many requests; wait a minute");
        }
        if body.len() > MAX_BODY {
            return error(TOO_LARGE, "the request is larger than 128 KB");
        }
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let what = path.strip_prefix(PREFIX).unwrap_or("");
        let key = auth.and_then(|a| a.strip_prefix("Bearer ")).map(str::trim).unwrap_or("");
        // Deleting one's own data works also when the server accepts nothing new.
        if (method, what) == ("DELETE", "mine") {
            return self.delete(key, query);
        }
        if !self.accept_uploads {
            return error(NOT_FOUND, "war driving is not enabled on this server");
        }
        match (method, what) {
            ("POST", "contributor") => self.register(body, client, now_ms),
            ("PATCH", "contributor") => {
                if let Err(refusal) = self.store.may_write(key) {
                    return refused(refusal);
                }
                let Some(name) = nickname(body) else { return error(BAD_REQUEST, NICKNAME_BODY) };
                match self.store.rename(key, name.as_deref()) {
                    Ok(()) => ok(json!({})),
                    Err(refusal) => refused(refusal),
                }
            }
            ("POST", "points") => self.points(key, body, now_ms),
            ("GET", "cells" | "top" | "points.csv" | "mine") => {
                // What has waited long enough is public from now.
                self.store.publish(now_ms);
                match what {
                    "cells" => self.cells(query),
                    "top" => ok(json!(self.store.top(now_ms))),
                    "points.csv" => self.csv(query),
                    _ => self.mine(key, query),
                }
            }
            _ => error(NOT_FOUND, "no such war driving request"),
        }
    }

    fn register(&mut self, body: &[u8], client: IpAddr, now_ms: u64) -> Reply {
        let Some(name) = nickname(body) else { return error(BAD_REQUEST, NICKNAME_BODY) };
        if self.limits.entry(client, now_ms).registrations >= REGISTRATIONS_PER_DAY {
            return error(TOO_MANY, "too many new contributors from this address today");
        }
        match self.store.register(name.as_deref()) {
            Ok((id, key)) => {
                self.limits.entry(client, now_ms).registrations += 1;
                ok(json!({"id": id, "key": key}))
            }
            Err(refusal) => refused(refusal),
        }
    }

    fn points(&mut self, key: &str, body: &[u8], now_ms: u64) -> Reply {
        // Before the body is looked at, so that a wrong key costs nothing.
        if let Err(refusal) = self.store.may_write(key) {
            return refused(refusal);
        }
        let batch = serde_json::from_slice::<Value>(body).ok().and_then(|mut v| match v.get_mut("points")?.take() {
            Value::Array(points) => Some(points),
            _ => None,
        });
        let Some(batch) = batch else { return error(BAD_REQUEST, "send JSON with a list of points") };
        if batch.len() > MAX_BATCH {
            return refused(Refusal::TooMany);
        }
        // A point that cannot be read is refused by itself; the rest of the batch goes on.
        let mut refusals = Vec::new();
        let mut points = Vec::with_capacity(batch.len());
        for value in batch {
            let id = value.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            match serde_json::from_value::<Point>(value) {
                Ok(point) => points.push(point),
                Err(_) => refusals.push((id, "format")),
            }
        }
        match self.store.add(key, points, now_ms) {
            Ok(added) => {
                refusals.extend(added.refused);
                let refused: Vec<Value> = refusals.into_iter().map(|(id, reason)| json!({"id": id, "reason": reason})).collect();
                ok(json!({"accepted": added.accepted, "refused": refused}))
            }
            Err(refusal) => refused(refusal),
        }
    }

    fn delete(&mut self, key: &str, query: &str) -> Reply {
        if let Err(refusal) = self.store.authenticate(key) {
            return refused(refusal);
        }
        // Anything unclear is an error: a mistyped trip must never delete everything.
        let trip = match query {
            "" => None,
            _ => match query.strip_prefix("trip=").filter(|t| parse_id(t).is_some()) {
                Some(trip) => Some(trip),
                None => return error(BAD_REQUEST, "use ?trip= with a trip ID, or nothing to delete everything"),
            },
        };
        match self.store.delete(key, trip) {
            Ok(deleted) => ok(json!({ "deleted": deleted })),
            Err(refusal) => refused(refusal),
        }
    }

    fn mine(&self, key: &str, query: &str) -> Reply {
        if let Err(refusal) = self.store.authenticate(key) {
            return refused(refusal);
        }
        let since = match parameter(query, "since") {
            Some(text) => text.parse::<u64>().ok(),
            None => Some(0),
        };
        let Some(since) = since else { return error(BAD_REQUEST, "give since= as milliseconds") };
        match self.store.mine(key, since, MINE_PAGE) {
            Ok(mine) => ok(json!(mine)),
            Err(refusal) => refused(refusal),
        }
    }

    fn cells(&self, query: &str) -> Reply {
        let bbox = parameter(query, "bbox").and_then(|text| {
            let numbers: Vec<f64> = text.split(',').map(|n| n.trim().parse().ok().filter(|n: &f64| n.is_finite())).collect::<Option<_>>()?;
            let bbox: [f64; 4] = numbers.try_into().ok()?;
            (bbox[0] <= bbox[2] && bbox[1] <= bbox[3]).then_some(bbox)
        });
        let Some(bbox) = bbox else { return error(BAD_REQUEST, "give bbox=minlon,minlat,maxlon,maxlat") };
        let radius = parameter(query, "radius").and_then(|r| r.parse().ok()).filter(|r| RADII.contains(r));
        let Some(radius) = radius else { return error(BAD_REQUEST, "give radius=250, 1000 or 5000") };
        let placement = parameter(query, "placement").filter(|p| !p.is_empty());
        if placement.as_deref().is_some_and(|p| !PLACEMENTS.contains(&p)) {
            return error(BAD_REQUEST, "unknown placement");
        }
        let antenna = parameter(query, "antenna").filter(|a| !a.is_empty());
        if antenna.as_deref().is_some_and(|a| !ANTENNAS.contains(&a)) {
            return error(BAD_REQUEST, "unknown antenna");
        }
        let cells = self.store.cells(bbox, radius, placement.as_deref(), antenna.as_deref());
        ok(json!({"radius_m": radius, "cells": cells}))
    }

    fn csv(&self, query: &str) -> Reply {
        let month = parameter(query, "month").and_then(|text| {
            let (year, month) = text.split_once('-')?;
            let digits = |s: &str, n| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
            if !digits(year, 4) || !digits(month, 2) {
                return None;
            }
            let month: u32 = month.parse().ok().filter(|m| (1..=12).contains(m))?;
            Some((year.parse::<i32>().ok()?, month))
        });
        let Some((year, month)) = month else { return error(BAD_REQUEST, "give month=YYYY-MM") };
        match self.store.csv(year, month) {
            Ok(csv) => (OK, CSV, csv.into_bytes()),
            Err(e) => {
                eprintln!("War driving: could not read the data: {e}");
                refused(Refusal::Disk)
            }
        }
    }

    /// What the dashboard asks for, behind the admin login.
    pub fn admin(&mut self, method: &str, path: &str, body: &[u8]) -> Reply {
        match (method, path) {
            ("GET", "/api/wardriving/contributors") => ok(json!({"contributors": self.store.admin_list()})),
            ("POST", "/api/wardriving/contributor") => {
                let request: Value = serde_json::from_slice(body).unwrap_or_default();
                let (Some(id), Some(action)) = (request["id"].as_str(), request["action"].as_str()) else {
                    return error(BAD_REQUEST, "send JSON with id and action");
                };
                let result = match action {
                    "rename" => {
                        let Some(name) = nickname(body) else { return error(BAD_REQUEST, NICKNAME_BODY) };
                        self.store.admin_rename(id, name.as_deref())
                    }
                    "delete" => self.store.admin_delete(id).map(|_| ()),
                    "block" => self.store.admin_block(id, true),
                    "unblock" => self.store.admin_block(id, false),
                    _ => return error(BAD_REQUEST, "unknown action"),
                };
                match result {
                    Ok(()) => ok(json!({})),
                    Err(Refusal::UnknownKey) => error(NOT_FOUND, "no such contributor"),
                    Err(refusal) => refused(refusal),
                }
            }
            _ => error(NOT_FOUND, "no such war driving request"),
        }
    }
}

/// The address the limits count a request on: the one the connection comes from, or, when that is the trusted proxy,
/// the last one in `X-Forwarded-For`, which the proxy added itself.
pub fn client_address(peer: IpAddr, forwarded_for: Option<&str>, trusted: Option<IpAddr>) -> IpAddr {
    if trusted.is_none_or(|t| t.to_canonical() != peer.to_canonical()) {
        return peer;
    }
    forwarded_for
        .and_then(|value| value.rsplit(',').next())
        .map(str::trim)
        .and_then(|last| last.parse::<IpAddr>().ok().or_else(|| last.parse::<SocketAddr>().ok().map(|a| a.ip())))
        .unwrap_or(peer)
}

/// The running server's war driving. `None` until [`init`], or when the data could not be read.
static SERVICE: Mutex<Option<Service>> = Mutex::new(None);
static TRUSTED_PROXY: Mutex<Option<IpAddr>> = Mutex::new(None);

/// Reads the data and applies the settings (maarse-server, at start).
pub fn init(data_dir: &Path, accept_uploads: bool, limit_mb: u64, proxy: Option<IpAddr>, delay_min: u64) -> std::io::Result<()> {
    *TRUSTED_PROXY.lock().unwrap_or_else(|e| e.into_inner()) = proxy;
    let mut store = Store::open(&data_dir.join("wardriving"), limit_mb.saturating_mul(1 << 20))?;
    store.set_delay(delay_min.saturating_mul(MINUTE_MS));
    *SERVICE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Service::new(store, accept_uploads));
    Ok(())
}

pub fn trusted_proxy() -> Option<IpAddr> {
    *TRUSTED_PROXY.lock().unwrap_or_else(|e| e.into_inner())
}

fn with_service(answer: impl FnOnce(&mut Service) -> Reply) -> Reply {
    match SERVICE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        Some(service) => answer(service),
        None => error(SERVER_ERROR, "the war driving data could not be opened; see the server log"),
    }
}

/// [`Service::handle`] of the running server.
pub fn handle(method: &str, target: &str, auth: Option<&str>, body: &[u8], client: IpAddr, now_ms: u64) -> Reply {
    with_service(|s| s.handle(method, target, auth, body, client, now_ms))
}

/// [`Service::admin`] of the running server.
pub fn admin(method: &str, path: &str, body: &[u8]) -> Reply {
    with_service(|s| s.admin(method, path, body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wardriving::store::tests::{Folder, NOW, hex_id, point, silent};
    use serde_json::{Value, json};

    const P: &str = "/api/public/wardriving/";
    const MINUTE: u64 = 60_000;
    const DAY: u64 = 86_400_000;

    struct Server {
        service: Service,
        folder: Folder,
        now: u64,
    }

    impl Server {
        fn new(accept: bool) -> Self {
            let folder = Folder::new();
            let service = Service::new(Store::open(&folder.0, 500 << 20).unwrap(), accept);
            Server { service, folder, now: NOW }
        }

        /// Sends one request from `client`; the answer must be JSON, or CSV for the open data.
        fn from(&mut self, client: &str, method: &str, what: &str, key: Option<&str>, body: &str) -> (u16, Value) {
            let auth = key.map(|k| format!("Bearer {k}"));
            let (status, content, body) = self.service.handle(
                method,
                &format!("{P}{what}"),
                auth.as_deref(),
                body.as_bytes(),
                client.parse().unwrap(),
                self.now,
            );
            let status = status.split(' ').next().unwrap().parse().unwrap();
            if content.starts_with("text/csv") {
                return (status, Value::String(String::from_utf8(body).unwrap()));
            }
            assert_eq!(content, "application/json; charset=utf-8");
            let value: Value = serde_json::from_slice(&body).unwrap();
            if status >= 400 {
                assert!(value["error"].as_str().is_some_and(|e| !e.is_empty()), "{value}");
            }
            (status, value)
        }

        fn ask(&mut self, method: &str, what: &str, key: Option<&str>, body: &str) -> (u16, Value) {
            // A new minute each time, so that only the tests of the limits meet them.
            self.now += MINUTE / 100;
            self.from("192.0.2.1", method, what, key, body)
        }

        fn register(&mut self, nickname: Value) -> String {
            let (status, reply) = self.ask("POST", "contributor", None, &json!({"nickname": nickname}).to_string());
            assert_eq!(status, 200, "{reply}");
            assert_eq!(reply["id"].as_str().unwrap().len(), 32);
            reply["key"].as_str().unwrap().to_string()
        }

        fn upload(&mut self, key: &str, points: Value) -> (u16, Value) {
            self.ask("POST", "points", Some(key), &json!({ "points": points }).to_string())
        }
    }

    const CELLS: &str = "cells?bbox=7.5,54.4,15.5,58.0&radius=250";

    #[test]
    fn a_contributor_registers_uploads_reads_and_deletes() {
        let mut server = Server::new(true);
        let key = server.register(json!("Driver"));
        let mut broken = serde_json::to_value(point(3, 1)).unwrap();
        broken["snr"] = json!("loud");
        let mut far = point(4, 4);
        far.lat = 40.0;
        let (status, reply) = server.upload(&key, json!([point(1, 1), silent(2, 2), broken, far, 7]));
        assert_eq!(status, 200, "{reply}");
        assert_eq!(reply["accepted"], json!([hex_id(1), hex_id(2)]));
        assert_eq!(
            reply["refused"],
            json!([{"id": hex_id(3), "reason": "format"}, {"id": "", "reason": "format"}, {"id": hex_id(4), "reason": "outside"}])
        );
        // Optional values may be left out or null.
        let mut bare = serde_json::to_value(point(5, 1)).unwrap();
        bare.as_object_mut().unwrap().remove("acc_m");
        bare["equipment"]["board"] = Value::Null;
        bare["equipment"]["gain_dbi"] = Value::Null;
        assert_eq!(server.upload(&key, json!([bare])).1["accepted"], json!([hex_id(5)]));

        let (status, cells) = server.ask("GET", CELLS, None, "");
        assert_eq!((status, &cells["radius_m"]), (200, &json!(250)));
        assert_eq!(cells["cells"][0]["points"], json!(3));
        assert_eq!(cells["cells"][0]["silent"], json!(1));
        assert_eq!(cells["cells"][0]["equipment"], json!([{"antenna": "builtin", "placement": "inside", "points": 3}]));
        // As a browser writes it, with the filters.
        let (status, cells) =
            server.ask("GET", "cells?bbox=7.5%2C54.4%2C15.5%2C58.0&radius=5000&placement=roof&antenna=", None, "");
        assert_eq!((status, cells["cells"].as_array().unwrap().len()), (200, 0));

        let (status, top) = server.ask("GET", "top", None, "");
        assert_eq!(status, 200);
        assert_eq!(top, json!({"month": [{"nickname": "Driver", "cells": 1}], "all": [{"nickname": "Driver", "cells": 1}], "contributors": 1, "points": 3}));

        let (status, csv) = server.ask("GET", "points.csv?month=2026-11", None, "");
        assert_eq!((status, csv.as_str().unwrap().lines().count()), (200, 4));

        assert_eq!(server.ask("PATCH", "contributor", Some(&key), r#"{"nickname":"Other"}"#), (200, json!({})));
        assert_eq!(server.ask("GET", "top", None, "").1["all"][0]["nickname"], json!("Other"));
        assert_eq!(server.ask("PATCH", "contributor", Some(&key), r#"{"nickname":null}"#), (200, json!({})));
        assert_eq!(server.ask("GET", "top", None, "").1["all"], json!([]));

        let trip = format!("mine?trip={}", hex_id(2));
        assert_eq!(server.ask("DELETE", &trip, Some(&key), ""), (200, json!({"deleted": 1})));
        assert_eq!(server.ask("DELETE", "mine", Some(&key), ""), (200, json!({"deleted": 2})));
        assert_eq!(server.ask("GET", CELLS, None, "").1["cells"], json!([]));
    }

    #[test]
    fn off_answers_404_but_delete_still_works() {
        let mut server = Server::new(true);
        let key = server.register(Value::Null);
        server.upload(&key, json!([point(1, 1)]));
        // The setting is switched off and the server starts again.
        server.service = Service::new(Store::open(&server.folder.0, 500 << 20).unwrap(), false);
        for (method, what, body) in [
            ("POST", "contributor", r#"{"nickname":null}"#),
            ("PATCH", "contributor", r#"{"nickname":"Name"}"#),
            ("POST", "points", r#"{"points":[]}"#),
            ("GET", CELLS, ""),
            ("GET", "top", ""),
            ("GET", "points.csv?month=2026-11", ""),
        ] {
            assert_eq!(server.ask(method, what, Some(&key), body).0, 404, "{method} {what}");
        }
        assert_eq!(server.ask("DELETE", "mine", Some(&key), ""), (200, json!({"deleted": 1})));
    }

    #[test]
    fn wrong_or_missing_key_is_401() {
        let mut server = Server::new(true);
        let key = server.register(Value::Null);
        let wrong = "0".repeat(64);
        for (method, what, body) in [
            ("PATCH", "contributor", r#"{"nickname":"Name"}"#),
            ("POST", "points", r#"{"points":[]}"#),
            ("DELETE", "mine", ""),
        ] {
            assert_eq!(server.ask(method, what, None, body).0, 401, "{method} {what}");
            assert_eq!(server.ask(method, what, Some(&wrong), body).0, 401, "{method} {what}");
        }
        for auth in [key.clone(), format!("Basic {key}"), "Bearer ".to_string()] {
            let reply = server.service.handle("DELETE", &format!("{P}mine"), Some(&auth), b"", "192.0.2.1".parse().unwrap(), NOW);
            assert!(reply.0.starts_with("401"), "{auth}");
        }
        assert_eq!(server.upload(&key, json!([])), (200, json!({"accepted": [], "refused": []})));
    }

    #[test]
    fn a_batch_of_501_is_413() {
        let mut server = Server::new(true);
        let key = server.register(Value::Null);
        let batch = |n| Value::Array(vec![json!({}); n]);
        assert_eq!(server.upload(&key, batch(501)).0, 413);
        let (status, reply) = server.upload(&key, batch(500));
        assert_eq!((status, reply["refused"].as_array().unwrap().len()), (200, 500));
        let large = format!(r#"{{"points":[],"x":"{}"}}"#, "a".repeat(MAX_BODY));
        assert_eq!(server.ask("POST", "points", Some(&key), &large).0, 413);
    }

    #[test]
    fn registration_is_limited_per_address() {
        let mut server = Server::new(true);
        server.register(json!("Taken"));
        for i in 0..9 {
            // Attempts that make nobody do not use up the day's registrations.
            assert_eq!(server.from("192.0.2.1", "POST", "contributor", None, r#"{"nickname":"taken"}"#).0, 409, "{i}");
            assert_eq!(server.from("192.0.2.1", "POST", "contributor", None, r#"{"nickname":null}"#).0, 200, "{i}");
        }
        let new = r#"{"nickname":null}"#;
        assert_eq!(server.from("192.0.2.1", "POST", "contributor", None, new).0, 429);
        // An IPv4 address written as IPv6 is the same address.
        assert_eq!(server.from("::ffff:192.0.2.1", "POST", "contributor", None, new).0, 429);
        assert_eq!(server.from("192.0.2.2", "POST", "contributor", None, new).0, 200);
        server.now += DAY;
        assert_eq!(server.from("192.0.2.1", "POST", "contributor", None, new).0, 200);
    }

    #[test]
    fn requests_are_limited_per_address() {
        let mut server = Server::new(true);
        server.now = NOW / MINUTE * MINUTE;
        for i in 0..120 {
            // One network in IPv6 counts as one address, as one customer has all of it.
            assert_eq!(server.from(&format!("2001:db8:1:2::{i:x}"), "GET", "top", None, "").0, 200, "{i}");
        }
        assert_eq!(server.from("2001:db8:1:2:ffff::1", "GET", "top", None, "").0, 429);
        assert_eq!(server.from("2001:db8:1:2::1", "DELETE", "mine", None, "").0, 429);
        assert_eq!(server.from("2001:db8:1:3::1", "GET", "top", None, "").0, 200);
        server.now += MINUTE;
        assert_eq!(server.from("2001:db8:1:2::1", "GET", "top", None, "").0, 200);
    }

    #[test]
    fn forwarded_address_only_from_the_trusted_proxy() {
        let ip = |text: &str| text.parse::<IpAddr>().unwrap();
        let (proxy, other) = (ip("10.0.0.5"), ip("198.51.100.7"));
        let client = ip("203.0.113.9");
        assert_eq!(client_address(proxy, Some("203.0.113.9"), Some(proxy)), client);
        // The last entry is the one the proxy added; the ones before it came with the request.
        assert_eq!(client_address(proxy, Some("1.2.3.4, 203.0.113.9"), Some(proxy)), client);
        assert_eq!(client_address(ip("::ffff:10.0.0.5"), Some(" 203.0.113.9 "), Some(proxy)), client);
        assert_eq!(client_address(proxy, Some("203.0.113.9:5555"), Some(proxy)), client);
        assert_eq!(client_address(proxy, Some("2001:db8::9"), Some(proxy)), ip("2001:db8::9"));
        // Nobody else is believed.
        assert_eq!(client_address(other, Some("203.0.113.9"), Some(proxy)), other);
        assert_eq!(client_address(proxy, Some("203.0.113.9"), None), proxy);
        for nonsense in [None, Some(""), Some("unknown"), Some("203.0.113.9, unknown")] {
            assert_eq!(client_address(proxy, nonsense, Some(proxy)), proxy, "{nonsense:?}");
        }
    }

    #[test]
    fn errors_are_json() {
        let mut server = Server::new(true);
        let key = server.register(json!("Taken"));
        let other = server.register(Value::Null);
        for (status, method, what, key, body) in [
            (400, "POST", "contributor", None, ""),
            (400, "POST", "contributor", None, "[]"),
            (400, "POST", "contributor", None, "{}"),
            (400, "POST", "contributor", None, r#"{"nickname":5}"#),
            (400, "POST", "contributor", None, r#"{"nickname":"x"}"#),
            (409, "POST", "contributor", None, r#"{"nickname":"TAKEN"}"#),
            (409, "PATCH", "contributor", Some(&other), r#"{"nickname":"taken"}"#),
            (400, "PATCH", "contributor", Some(&other), "{}"),
            (400, "POST", "points", Some(&key), "{"),
            (400, "POST", "points", Some(&key), "{}"),
            (400, "POST", "points", Some(&key), r#"{"points":1}"#),
            (400, "GET", "cells", None, ""),
            (400, "GET", "cells?radius=250", None, ""),
            (400, "GET", "cells?bbox=7.5,54.4,15.5,58.0", None, ""),
            (400, "GET", "cells?bbox=7.5,54.4,15.5,58.0&radius=300", None, ""),
            (400, "GET", "cells?bbox=7.5,54.4,15.5&radius=250", None, ""),
            (400, "GET", "cells?bbox=15.5,54.4,7.5,58.0&radius=250", None, ""),
            (400, "GET", "cells?bbox=7.5,54.4,inf,58.0&radius=250", None, ""),
            (400, "GET", "cells?bbox=7.5,54.4,15.5,58.0&radius=250&placement=moon", None, ""),
            (400, "GET", "cells?bbox=7.5,54.4,15.5,58.0&radius=250&antenna=dish", None, ""),
            (400, "GET", "points.csv", None, ""),
            (400, "GET", "points.csv?month=2026-13", None, ""),
            (400, "GET", "points.csv?month=2026-1", None, ""),
            (400, "GET", "points.csv?month=+026-01", None, ""),
            (404, "GET", "nothing", None, ""),
            (404, "PUT", "points", None, ""),
        ] {
            let reply = server.ask(method, what, key.map(String::as_str), body);
            assert_eq!(reply.0, status, "{method} {what} {body}: {}", reply.1);
        }
        assert_eq!(server.ask("POST", "contributor", None, r#"{"nickname":"taken"}"#).1, json!({"error": "nickname taken"}));
    }

    #[test]
    fn a_deletion_with_an_unclear_request_deletes_nothing() {
        let mut server = Server::new(true);
        let key = server.register(Value::Null);
        server.upload(&key, json!([point(1, 1)]));
        let full = hex_id(1);
        for what in ["mine?trip=", "mine?trip=12", "mine?tripp=x", &format!("mine?trip={full}&all=1"), &format!("mine?Trip={full}")] {
            assert_eq!(server.ask("DELETE", what, Some(&key), "").0, 400, "{what}");
        }
        assert_eq!(server.ask("GET", "top", None, "").1["points"], json!(1));
    }

    #[test]
    fn blocked_and_full_have_their_own_answers() {
        let mut server = Server::new(true);
        let key = server.register(Value::Null);
        let id = server.service.store().admin_list()[0].id.clone();
        server.service.store().admin_block(&id, true).unwrap();
        assert_eq!(server.upload(&key, json!([point(1, 1)])).0, 403);
        assert_eq!(server.ask("PATCH", "contributor", Some(&key), r#"{"nickname":"Name"}"#).0, 403);
        assert_eq!(server.ask("DELETE", "mine", Some(&key), "").0, 200);

        let folder = Folder::new();
        server.service = Service::new(Store::open(&folder.0, 300).unwrap(), true);
        let key = server.register(Value::Null);
        assert_eq!(server.upload(&key, json!([point(1, 1)])).0, 507);
        assert_eq!(server.ask("POST", "contributor", None, r#"{"nickname":null}"#).0, 507);
    }

    #[test]
    fn mine_needs_a_key_and_shows_what_others_do_not_see_yet() {
        let mut server = Server::new(true);
        server.service.store().set_delay(60 * MINUTE);
        let key = server.register(json!("Driver"));
        server.upload(&key, json!([point(1, 1)]));
        assert_eq!(server.ask("GET", CELLS, None, "").1["cells"], json!([]));
        assert_eq!(server.ask("GET", "top", None, "").1["points"], json!(0));
        assert_eq!(server.ask("GET", "mine", None, "").0, 401);
        assert_eq!(server.ask("GET", "mine?since=soon", Some(&key), "").0, 400);
        let (status, mine) = server.ask("GET", "mine?since=0", Some(&key), "");
        assert_eq!(status, 200, "{mine}");
        assert_eq!(mine["points"][0]["id"], json!(hex_id(1)));
        assert_eq!(mine["points"][0]["published"], json!(false));
        assert!(mine["points"][0]["got"].as_u64().unwrap() >= NOW);
        assert_eq!(mine["more"], json!(false));
        let next = mine["next"].as_u64().unwrap();
        assert_eq!(server.ask("GET", &format!("mine?since={next}"), Some(&key), "").1["points"], json!([]));
        // An hour later everybody sees it.
        server.now += 61 * MINUTE;
        assert_eq!(server.ask("GET", CELLS, None, "").1["cells"][0]["points"], json!(1));
        assert_eq!(server.ask("GET", "top", None, "").1["all"][0]["nickname"], json!("Driver"));
        assert_eq!(server.ask("GET", "mine", Some(&key), "").1["points"][0]["published"], json!(true));
    }
}
