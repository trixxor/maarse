//! The war driving data: contributors and their points.
//!
//! Files in the folder given to [`Store::open`]:
//!
//! * `contributors.json`: random ID, SHA-256 of the secret key, nickname and block mark of every contributor,
//!   always written as a whole to a temporary file and moved into place.
//! * `points-YYYY-MM-DD.jsonl`: the points received that day (UTC), one JSON object per line, appended. A file is
//!   rewritten only when points are deleted, so deleted data really leaves the disk.
//!
//! What is needed to check uploads and to draw the map is kept in memory and rebuilt from the files at start.

use super::hex::{self, CellKey};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

const DAY_MS: u64 = 86_400_000;
/// A point may be this far ahead of the server's clock and this old.
const MAX_AHEAD_MS: u64 = 5 * 60_000;
const MAX_AGE_MS: u64 = 30 * DAY_MS;
/// The fastest believable movement between two points of a trip: 250 km/h.
const MAX_SPEED_M_PER_S: f64 = 250.0 / 3.6;
/// A difference this small is never a jump: two position fixes close in time do not agree to the metre.
const JITTER_M: f64 = 100.0;
/// Denmark, as latitude and longitude ranges.
const LATITUDES: std::ops::RangeInclusive<f64> = 54.4..=58.0;
const LONGITUDES: std::ops::RangeInclusive<f64> = 7.5..=15.5;
const SNR_DB: std::ops::RangeInclusive<i32> = -32..=32;
const RSSI_DBM: std::ops::RangeInclusive<i32> = -150..=-1;
const MAX_NOTE_CHARS: usize = 60;
const MAX_APP_CHARS: usize = 40;
pub const ANTENNAS: [&str; 5] = ["builtin", "stick", "magnetic", "outdoor", "other"];
pub const PLACEMENTS: [&str; 4] = ["inside", "roof", "outside", "on_foot"];
const POSITIONS: [&str; 2] = ["radio", "device"];
const CONTRIBUTORS: &str = "contributors.json";

/// The radio settings a point was measured with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Radio {
    pub freq_khz: u32,
    pub bw_hz: u32,
    pub sf: u8,
    pub cr: u8,
    pub tx_dbm: i16,
}

/// The board and antenna a point was measured with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Equipment {
    pub board: Option<u16>,
    pub antenna: String,
    pub gain_dbi: Option<f64>,
    pub placement: String,
    pub note: String,
}

/// One measurement, as it is sent and stored.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub id: String,
    pub trip: String,
    /// Milliseconds since 1970, UTC.
    pub t: u64,
    pub lat: f64,
    pub lon: f64,
    pub pos: String,
    pub acc_m: Option<f64>,
    pub kind: String,
    pub node: Option<String>,
    pub snr: Option<i32>,
    pub rssi: Option<i32>,
    /// How well the node heard us (dB), when it answered our scan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snr_up: Option<i32>,
    pub radio: Radio,
    pub equipment: Equipment,
    pub app: String,
}

/// Why a whole request is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    UnknownKey,
    Blocked,
    NicknameTaken,
    BadNickname,
    TooMany,
    StorageFull,
    /// The data could not be read or written.
    Disk,
}

/// What became of a batch: the IDs that are stored (now or already), and the refused ones with their reason.
#[derive(Debug, Default, PartialEq)]
pub struct Added {
    pub accepted: Vec<String>,
    pub refused: Vec<(String, &'static str)>,
}

/// A contributor as the dashboard sees it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AdminEntry {
    pub id: String,
    pub nickname: Option<String>,
    pub points: usize,
    pub blocked: bool,
}

/// A contributor as stored in `contributors.json`.
#[derive(Clone, Serialize, Deserialize)]
struct Contributor {
    id: String,
    /// SHA-256 of the secret key; the key itself is never stored.
    key_hash: String,
    nickname: Option<String>,
    blocked: bool,
}

#[derive(Serialize, Deserialize)]
struct ContributorFile {
    contributors: Vec<Contributor>,
}

/// One line of a point file: the contributor, when the server received the point, and the point.
#[derive(Serialize)]
struct RecordOut<'a> {
    c: &'a str,
    got: u64,
    p: &'a Point,
}

#[derive(Deserialize)]
struct Record {
    c: String,
    got: u64,
    p: Point,
}

/// What is kept in memory about a stored point.
struct Measured {
    trip: u128,
    t: u64,
    lat: f64,
    lon: f64,
    antenna: u8,
    placement: u8,
    /// The node heard, the SNR and the signal strength; `None` for a silent
    /// point.
    heard: Option<(u128, i32, Option<i32>)>,
    /// When the server received it; its day names the file that holds it.
    got: u64,
}

/// The positions of a trip in the order of time.
type Trip = BTreeMap<(u64, u128), (f64, f64)>;

struct Member {
    info: Contributor,
    points: HashMap<u128, Measured>,
    trips: HashMap<u128, Trip>,
}

impl Member {
    fn new(info: Contributor) -> Self {
        Member { info, points: HashMap::new(), trips: HashMap::new() }
    }

    fn insert(&mut self, id: u128, m: Measured) {
        self.trips.entry(m.trip).or_default().insert((m.t, id), (m.lat, m.lon));
        self.points.insert(id, m);
    }

    fn remove(&mut self, id: u128) {
        let Some(m) = self.points.remove(&id) else { return };
        if let Some(trip) = self.trips.get_mut(&m.trip) {
            trip.remove(&(m.t, id));
            if trip.is_empty() {
                self.trips.remove(&m.trip);
            }
        }
    }
}

fn hex_text(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn random_hex<const N: usize>() -> String {
    let mut bytes = [0u8; N];
    OsRng.fill_bytes(&mut bytes);
    hex_text(&bytes)
}

fn key_hash(key: &str) -> String {
    hex_text(&Sha256::digest(key.as_bytes()))
}

/// A point ID, trip ID or node address: exactly 32 hexadecimal characters.
pub fn parse_id(text: &str) -> Option<u128> {
    if text.len() != 32 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u128::from_str_radix(text, 16).ok()
}

/// Checks that a point has the shape of the wire format, and takes what the memory needs from it.
fn measure(p: &Point, got: u64) -> Option<(u128, Measured)> {
    let id = parse_id(&p.id)?;
    let trip = parse_id(&p.trip)?;
    let antenna = ANTENNAS.iter().position(|a| *a == p.equipment.antenna)? as u8;
    let placement = PLACEMENTS.iter().position(|a| *a == p.equipment.placement)? as u8;
    let heard = match (p.kind.as_str(), &p.node, p.snr, p.rssi) {
        ("heard", Some(node), Some(snr), rssi) => Some((parse_id(node)?, snr, rssi)),
        ("silent", None, None, None) => None,
        _ => return None,
    };
    let finite = |v: Option<f64>| v.is_none_or(f64::is_finite);
    if !POSITIONS.contains(&p.pos.as_str())
        || p.equipment.note.chars().count() > MAX_NOTE_CHARS
        || p.app.chars().count() > MAX_APP_CHARS
        || !finite(p.equipment.gain_dbi)
        || !finite(p.acc_m)
        || p.acc_m.is_some_and(|a| a < 0.0)
        || (heard.is_none() && p.snr_up.is_some())
    {
        return None;
    }
    Some((id, Measured { trip, t: p.t, lat: p.lat, lon: p.lon, antenna, placement, heard, got }))
}

/// Why a well formed point is not believed, if it is not.
fn out_of_range(p: &Point, now_ms: u64) -> Option<&'static str> {
    if !LATITUDES.contains(&p.lat) || !LONGITUDES.contains(&p.lon) {
        return Some("outside");
    }
    if p.snr.is_some_and(|v| !SNR_DB.contains(&v)) || p.snr_up.is_some_and(|v| !SNR_DB.contains(&v)) || p.rssi.is_some_and(|v| !RSSI_DBM.contains(&v)) {
        return Some("signal");
    }
    if p.t > now_ms.saturating_add(MAX_AHEAD_MS) || p.t < now_ms.saturating_sub(MAX_AGE_MS) {
        return Some("time");
    }
    None
}

/// Is the movement between two (time, latitude, longitude) faster than anything believable?
fn too_fast(a: (u64, f64, f64), b: (u64, f64, f64)) -> bool {
    let north = (b.1 - a.1) * 110_570.0;
    let east = (b.2 - a.2) * 111_320.0 * ((a.1 + b.1) / 2.0).to_radians().cos();
    let seconds = a.0.abs_diff(b.0) as f64 / 1000.0;
    east.hypot(north) > (seconds * MAX_SPEED_M_PER_S).max(JITTER_M)
}

/// Compares a new point with the points just before and just after it among the stored ones and the new ones.
fn jumps(trips: [Option<&Trip>; 2], at: (u64, u128), lat: f64, lon: f64) -> bool {
    let trips = trips.into_iter().flatten();
    let before = trips.clone().filter_map(|t| t.range(..at).next_back()).max_by_key(|(k, _)| **k);
    let after = trips.filter_map(|t| t.range(at..).next()).min_by_key(|(k, _)| **k);
    [before, after].into_iter().flatten().any(|(&(t, _), &(a, o))| too_fast((t, a, o), (at.0, lat, lon)))
}

/// 3 to 20 characters: letters, digits, space, `-`, `_` and `.`, with no space at either end.
fn good_nickname(name: &str) -> bool {
    // Characters that count as letters but show nothing, which would make an invisible name.
    const INVISIBLE: [char; 4] = ['\u{115f}', '\u{1160}', '\u{3164}', '\u{ffa0}'];
    (3..=20).contains(&name.chars().count())
        && !name.starts_with(' ')
        && !name.ends_with(' ')
        && name.chars().all(|c| (c.is_alphabetic() && !INVISIBLE.contains(&c)) || c.is_ascii_digit() || " -_.".contains(c))
}

/// The UTC date of a time as `YYYY-MM-DD`.
fn date_text(ms: u64) -> String {
    let date = time::OffsetDateTime::from_unix_timestamp((ms / 1000) as i64).map_or(time::Date::MAX, |t| t.date());
    format!("{:04}-{:02}-{:02}", date.year(), u8::from(date.month()), date.day())
}

fn file_name(day: u64) -> String {
    format!("points-{}.jsonl", date_text(day * DAY_MS))
}

fn is_point_file(name: &str) -> bool {
    name.starts_with("points-") && name.ends_with(".jsonl")
}

/// Writes a whole file so that it is either the old one or the new one, also if the server stops in between.
fn replace_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let temporary = PathBuf::from(temporary);
    let mut file = std::fs::File::create(&temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&temporary, path)
}

/// Adds whole lines to a file and returns once they are on the disk. Gives the number of bytes the file grew.
fn append_lines(path: &Path, lines: &[u8]) -> io::Result<u64> {
    let mut file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)?;
    let before = file.seek(SeekFrom::End(0))?;
    let mut torn = false;
    if before > 0 {
        let mut last = [0u8];
        file.seek(SeekFrom::End(-1))?;
        file.read_exact(&mut last)?;
        torn = last[0] != b'\n';
    }
    let written = (if torn { file.write_all(b"\n") } else { Ok(()) })
        .and_then(|()| file.write_all(lines))
        .and_then(|()| file.sync_data());
    if let Err(error) = written {
        let _ = file.set_len(before);
        return Err(error);
    }
    Ok(lines.len() as u64 + u64::from(torn))
}

fn disk(error: io::Error) -> Refusal {
    eprintln!("War driving: could not read or write the data: {error}");
    Refusal::Disk
}

/// How many contributors a top list names at most.
const TOP_NAMES: usize = 100;
/// The corner radii of the map's hexagons, in metres.
pub const RADII: [u32; 3] = [250, 1000, 5000];

/// How many of a cell's points were made with one kind of equipment.
#[derive(Debug, PartialEq, Serialize)]
pub struct EquipmentCount {
    pub antenna: &'static str,
    pub placement: &'static str,
    pub points: u32,
}

/// How well one node was heard in a cell: the best SNR, the signal strength
/// measured with it, and how many points heard the node.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NodeHeard {
    pub node: String,
    pub snr: i32,
    pub rssi: Option<i32>,
    pub points: u32,
}

/// The totals of one node in a bucket.
#[derive(Clone, Copy)]
struct Signal {
    snr: i32,
    rssi: Option<i32>,
    points: u32,
}

fn add_signal(nodes: &mut BTreeMap<u128, Signal>, node: u128, more: Signal) {
    nodes
        .entry(node)
        .and_modify(|s| {
            s.points += more.points;
            if (more.snr, more.rssi) > (s.snr, s.rssi) {
                (s.snr, s.rssi) = (more.snr, more.rssi);
            }
        })
        .or_insert(more);
}

/// A hexagon of the published map.
#[derive(Debug, PartialEq, Serialize)]
pub struct Cell {
    pub lat: f64,
    pub lon: f64,
    pub snr: Option<i32>,
    pub points: u32,
    pub silent: u32,
    pub nodes: Vec<String>,
    /// The same nodes with how well each was heard.
    pub heard: Vec<NodeHeard>,
    pub equipment: Vec<EquipmentCount>,
    pub last: String,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Ranked {
    pub nickname: String,
    pub cells: usize,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Top {
    pub month: Vec<Ranked>,
    pub all: Vec<Ranked>,
    pub contributors: usize,
    pub points: usize,
}

/// The totals of the points of one cell made with one antenna and placement.
#[derive(Default)]
struct Bucket {
    points: u32,
    silent: u32,
    best: Option<i32>,
    /// Time of the latest point.
    last: u64,
    nodes: BTreeMap<u128, Signal>,
}

/// A cell's totals by (antenna, placement), so that the filters can be applied when asked.
type CellTotals = BTreeMap<(u8, u8), Bucket>;

fn add_to_totals(totals: &mut [HashMap<CellKey, CellTotals>; 3], m: &Measured) {
    for (map, radius) in totals.iter_mut().zip(RADII) {
        let key = hex::cell_of(m.lat, m.lon, f64::from(radius));
        let bucket = map.entry(key).or_default().entry((m.antenna, m.placement)).or_default();
        bucket.points += 1;
        bucket.last = bucket.last.max(m.t);
        match m.heard {
            Some((node, snr, rssi)) => {
                bucket.best = bucket.best.max(Some(snr));
                add_signal(&mut bucket.nodes, node, Signal { snr, rssi, points: 1 });
            }
            None => bucket.silent += 1,
        }
    }
}

/// A position as it is published: four decimals, about 10 m.
fn rounded(degrees: f64) -> f64 {
    (degrees * 10_000.0).round() / 10_000.0
}

/// Start and end of a calendar month in UTC, in milliseconds.
fn month_span(year: i32, month: u32) -> Option<(i64, i64)> {
    let start = |year: i32, month: u32| {
        let month = time::Month::try_from(u8::try_from(month).ok()?).ok()?;
        let date = time::Date::from_calendar_date(year, month, 1).ok()?;
        Some(date.midnight().assume_utc().unix_timestamp() * 1000)
    };
    let end = if month == 12 { start(year.checked_add(1)?, 1) } else { start(year, month + 1) };
    Some((start(year, month)?, end?))
}

/// Free text as a CSV field that no spreadsheet runs as a formula. A spreadsheet that separates on semicolons does
/// not see the quotes, so line breaks and semicolons are replaced rather than quoted.
fn csv_text(text: &str) -> String {
    let mut clean: String = text
        .chars()
        .map(|c| match c {
            c if c.is_control() => ' ',
            ';' => ',',
            c => c,
        })
        .collect();
    if clean.trim_start().starts_with(['=', '+', '-', '@', '\u{ff1d}', '\u{ff0b}', '\u{ff0d}', '\u{ff20}']) {
        clean.insert(0, '\'');
    }
    if clean.contains([',', '"']) || clean.starts_with(' ') || clean.ends_with(' ') {
        clean = format!("\"{}\"", clean.replace('"', "\"\""));
    }
    clean
}

fn csv_row(p: &Point) -> String {
    fn or_empty<T: ToString>(value: Option<T>) -> String {
        value.map(|v| v.to_string()).unwrap_or_default()
    }
    [
        date_text(p.t),
        format!("{:.4}", p.lat),
        format!("{:.4}", p.lon),
        p.kind.clone(),
        or_empty(p.node.as_deref()),
        or_empty(p.snr),
        or_empty(p.rssi),
        p.radio.freq_khz.to_string(),
        p.radio.bw_hz.to_string(),
        p.radio.sf.to_string(),
        p.radio.cr.to_string(),
        p.radio.tx_dbm.to_string(),
        or_empty(p.equipment.board),
        p.equipment.antenna.clone(),
        or_empty(p.equipment.gain_dbi.map(|g| (g * 100.0).round() / 100.0)),
        p.equipment.placement.clone(),
        p.pos.clone(),
        csv_text(&p.equipment.note),
        // Added after the first columns, so older readers keep working.
        or_empty(p.snr_up),
    ]
    .join(",")
}

const CSV_HEADER: &str = "date,latitude,longitude,kind,node,snr_db,rssi_dbm,freq_khz,bw_hz,sf,cr,tx_dbm,board,antenna,gain_dbi,placement,position_source,note,snr_up_db";

impl Store {
    /// The cells of one radius that reach into the area `[min lon, min lat, max lon, max lat]`, counting only the
    /// points with the asked placement and antenna. Sorted from south to north.
    pub fn cells(&self, bbox: [f64; 4], radius_m: u32, placement: Option<&str>, antenna: Option<&str>) -> Vec<Cell> {
        let Some(size) = RADII.iter().position(|&r| r == radius_m) else { return Vec::new() };
        let radius = f64::from(radius_m);
        // A cell reaches at most one corner radius from its centre.
        let margin_lat = radius / 110_570.0;
        let margin_lon = radius / (111_320.0 * LATITUDES.end().to_radians().cos());
        let [min_lon, min_lat, max_lon, max_lat] = bbox;
        let wanted = |name: &str, filter: Option<&str>| filter.is_none_or(|f| f == name);
        let mut cells = Vec::new();
        for (&key, buckets) in &self.totals[size] {
            let (lat, lon) = hex::centre(key, radius);
            if lat < min_lat - margin_lat || lat > max_lat + margin_lat || lon < min_lon - margin_lon || lon > max_lon + margin_lon {
                continue;
            }
            let mut sum = Bucket::default();
            let mut equipment = Vec::new();
            for (&(a, p), bucket) in buckets {
                let (a, p) = (ANTENNAS[usize::from(a)], PLACEMENTS[usize::from(p)]);
                if !wanted(a, antenna) || !wanted(p, placement) {
                    continue;
                }
                sum.points += bucket.points;
                sum.silent += bucket.silent;
                sum.best = sum.best.max(bucket.best);
                sum.last = sum.last.max(bucket.last);
                for (&node, &signal) in &bucket.nodes {
                    add_signal(&mut sum.nodes, node, signal);
                }
                equipment.push(EquipmentCount { antenna: a, placement: p, points: bucket.points });
            }
            if sum.points == 0 {
                continue;
            }
            cells.push(Cell {
                lat: rounded(lat),
                lon: rounded(lon),
                snr: sum.best,
                points: sum.points,
                silent: sum.silent,
                nodes: sum.nodes.keys().map(|n| format!("{n:032x}")).collect(),
                heard: sum.nodes.iter().map(|(n, s)| NodeHeard { node: format!("{n:032x}"), snr: s.snr, rssi: s.rssi, points: s.points }).collect(),
                equipment,
                last: date_text(sum.last),
            });
        }
        cells.sort_by(|a, b| a.lat.total_cmp(&b.lat).then(a.lon.total_cmp(&b.lon)));
        cells
    }

    /// Who has heard the network in the most different 250 m cells, this calendar month (UTC) and all time. A
    /// contributor without a nickname, or a blocked one, counts only in the totals.
    pub fn top(&self, now_ms: u64) -> Top {
        let now = time::OffsetDateTime::from_unix_timestamp((now_ms / 1000) as i64).ok();
        let month = now.and_then(|t| month_span(t.year(), u32::from(u8::from(t.month()))));
        let mut top = Top { month: Vec::new(), all: Vec::new(), contributors: 0, points: 0 };
        for member in self.members.values() {
            let public: Vec<&Measured> = member.points.values().filter(|m| self.is_public(m.got)).collect();
            if public.is_empty() {
                continue;
            }
            top.contributors += 1;
            top.points += public.len();
            let Some(nickname) = member.info.nickname.as_ref().filter(|_| !member.info.blocked) else { continue };
            let mut all = HashSet::new();
            let mut this_month = HashSet::new();
            for m in public.into_iter().filter(|m| m.heard.is_some()) {
                let key = hex::cell_of(m.lat, m.lon, f64::from(RADII[0]));
                all.insert(key);
                if month.is_some_and(|(start, end)| (start..end).contains(&(m.t as i64))) {
                    this_month.insert(key);
                }
            }
            for (list, cells) in [(&mut top.month, this_month.len()), (&mut top.all, all.len())] {
                if cells > 0 {
                    list.push(Ranked { nickname: nickname.clone(), cells });
                }
            }
        }
        for list in [&mut top.month, &mut top.all] {
            list.sort_by(|a, b| b.cells.cmp(&a.cells).then_with(|| a.nickname.cmp(&b.nickname)));
            list.truncate(TOP_NAMES);
        }
        top
    }

    /// The open data of the points measured in a calendar month (UTC): the date but never the time, four decimals,
    /// and nothing that names a contributor, a point or a trip. The rows are sorted by their text, so their order
    /// says nothing about the order in which they were measured or received.
    pub fn csv(&self, year: i32, month: u32) -> io::Result<String> {
        let mut rows = Vec::new();
        if let Some((start, end)) = month_span(year, month).filter(|&(_, end)| end > 0) {
            // A point is received at most 5 minutes before and 30 days after it was measured.
            let first = file_name((start.max(0) as u64).saturating_sub(MAX_AHEAD_MS) / DAY_MS);
            let last = file_name((end as u64 + MAX_AGE_MS) / DAY_MS);
            let mut names = Vec::new();
            match std::fs::read_dir(&self.dir) {
                Ok(entries) => {
                    for entry in entries {
                        let name = entry?.file_name().to_string_lossy().into_owned();
                        if is_point_file(&name) && name >= first && name <= last {
                            names.push(name);
                        }
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
            let mut seen = HashSet::new();
            for name in names {
                let bytes = std::fs::read(self.dir.join(name))?;
                for line in bytes.split(|&b| b == b'\n').filter(|l| !l.is_empty()) {
                    let Ok(record) = serde_json::from_slice::<Record>(line) else { continue };
                    if !(start..end).contains(&(record.p.t as i64)) {
                        continue;
                    }
                    // Only what the memory holds: the same points as on the map, each once.
                    let Some(id) = parse_id(&record.p.id) else { continue };
                    let public = self.members.get(&record.c).and_then(|m| m.points.get(&id)).is_some_and(|m| self.is_public(m.got));
                    if public && seen.insert((record.c, id)) {
                        rows.push(csv_row(&record.p));
                    }
                }
            }
        }
        rows.sort_unstable();
        let mut csv = format!("{CSV_HEADER}\r\n");
        for row in rows {
            csv.push_str(&row);
            csv.push_str("\r\n");
        }
        Ok(csv)
    }
}

/// One of a contributor's own points, as they get it back.
#[derive(Debug, Serialize)]
pub struct Own {
    #[serde(flatten)]
    pub point: Point,
    /// When the server received it.
    pub got: u64,
    /// Whether everybody sees it by now.
    pub published: bool,
}

/// A page of a contributor's own points; `next` is the `since` to ask with next time.
#[derive(Debug, Serialize)]
pub struct Mine {
    pub points: Vec<Own>,
    pub next: u64,
    pub more: bool,
}

/// All war driving data of a server.
pub struct Store {
    dir: PathBuf,
    limit: u64,
    /// Bytes in the data files, and of those the contributor file.
    used: u64,
    contributors_size: u64,
    members: HashMap<String, Member>,
    /// Key hash to contributor ID.
    keys: HashMap<String, String>,
    /// The map's cells for each of [`RADII`], of the published points.
    totals: [HashMap<CellKey, CellTotals>; 3],
    /// How long after it is received others see a point.
    delay_ms: u64,
    /// Points received up to this time are published. It never goes back.
    public_to: u64,
    /// The points still waiting: (received, contributor, point).
    pending: BTreeSet<(u64, String, u128)>,
}

impl Store {
    /// Reads the data in `dir`. The folder is made when something is first written.
    pub fn open(dir: &Path, limit_bytes: u64) -> io::Result<Store> {
        let mut store = Store {
            dir: dir.to_path_buf(),
            limit: limit_bytes,
            used: 0,
            contributors_size: 0,
            members: HashMap::new(),
            keys: HashMap::new(),
            totals: Default::default(),
            delay_ms: 0,
            public_to: 0,
            pending: BTreeSet::new(),
        };
        let mut files = Vec::new();
        match std::fs::read_dir(dir) {
            Ok(entries) => {
                for entry in entries {
                    let name = entry?.file_name().to_string_lossy().into_owned();
                    if name.ends_with(".tmp") {
                        // Left over from a stop in the middle of writing; the real file is complete.
                        std::fs::remove_file(dir.join(&name))?;
                    } else if is_point_file(&name) {
                        files.push(name);
                    }
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        match std::fs::read(dir.join(CONTRIBUTORS)) {
            Ok(bytes) => {
                let file: ContributorFile = serde_json::from_slice(&bytes)
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("{CONTRIBUTORS}: {e}")))?;
                store.contributors_size = bytes.len() as u64;
                store.used = store.contributors_size;
                for c in file.contributors {
                    store.keys.insert(c.key_hash.clone(), c.id.clone());
                    store.members.insert(c.id.clone(), Member::new(c));
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        files.sort();
        for name in files {
            store.load(&dir.join(name))?;
        }
        store.rebuild_totals();
        Ok(store)
    }

    fn rebuild_totals(&mut self) {
        self.totals = Default::default();
        self.pending.clear();
        let (delay, public_to) = (self.delay_ms, self.public_to);
        for (id, member) in &self.members {
            for (&point, m) in &member.points {
                if delay == 0 || m.got <= public_to {
                    add_to_totals(&mut self.totals, m);
                } else {
                    self.pending.insert((m.got, id.clone(), point));
                }
            }
        }
    }

    fn is_public(&self, got: u64) -> bool {
        self.delay_ms == 0 || got <= self.public_to
    }

    /// Sets how long others wait to see a point. Call [`Store::publish`] before reading.
    pub fn set_delay(&mut self, delay_ms: u64) {
        self.delay_ms = delay_ms;
        self.public_to = 0;
        self.rebuild_totals();
    }

    /// Publishes the points whose delay has passed at `now_ms`.
    pub fn publish(&mut self, now_ms: u64) {
        if self.delay_ms == 0 {
            return;
        }
        self.public_to = self.public_to.max(now_ms.saturating_sub(self.delay_ms));
        while self.pending.first().is_some_and(|(got, ..)| *got <= self.public_to) {
            let Some((_, id, point)) = self.pending.pop_first() else { break };
            if let Some(m) = self.members.get(&id).and_then(|member| member.points.get(&point)) {
                add_to_totals(&mut self.totals, m);
            }
        }
    }

    /// A contributor's own points received at or after `since`, published or not, oldest first: about `limit` of
    /// them, never cutting apart those received in the same millisecond.
    pub fn mine(&self, key: &str, since: u64, limit: usize) -> Result<Mine, Refusal> {
        let id = self.id_of(key)?;
        let member = &self.members[&id];
        let days: BTreeSet<u64> = member.points.values().filter(|m| m.got >= since).map(|m| m.got / DAY_MS).collect();
        let mut found: Vec<(u128, Own)> = Vec::new();
        let mut seen = HashSet::new();
        let mut days = days.into_iter().peekable();
        while found.len() < limit {
            let Some(day) = days.next() else { break };
            let bytes = std::fs::read(self.dir.join(file_name(day))).map_err(disk)?;
            let from = found.len();
            for line in bytes.split(|&b| b == b'\n').filter(|l| !l.is_empty()) {
                let Ok(record) = serde_json::from_slice::<Record>(line) else { continue };
                if record.c != id || record.got < since {
                    continue;
                }
                let Some(point) = parse_id(&record.p.id) else { continue };
                if member.points.contains_key(&point) && seen.insert(point) {
                    let published = self.is_public(record.got);
                    found.push((point, Own { point: record.p, got: record.got, published }));
                }
            }
            found[from..].sort_by_key(|(point, own)| (own.got, *point));
        }
        let mut more = days.peek().is_some();
        if found.len() > limit && limit > 0 {
            let last = found[limit - 1].1.got;
            let end = found.iter().rposition(|(_, own)| own.got == last).map_or(limit, |i| i + 1);
            more |= end < found.len();
            found.truncate(end);
        }
        let next = found.last().map_or(since, |(_, own)| own.got + 1);
        Ok(Mine { points: found.into_iter().map(|(_, own)| own).collect(), next, more })
    }

    fn load(&mut self, path: &Path) -> io::Result<()> {
        let mut bytes = std::fs::read(path)?;
        if bytes.last().is_some_and(|&b| b != b'\n') {
            // The last line was never finished, so it was never confirmed: cut it off.
            bytes.truncate(bytes.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1));
            std::fs::OpenOptions::new().write(true).open(path)?.set_len(bytes.len() as u64)?;
            eprintln!("War driving: removed an unfinished last line from {}", path.display());
        }
        self.used += bytes.len() as u64;
        let mut unreadable = 0;
        for line in bytes.split(|&b| b == b'\n').filter(|l| !l.is_empty()) {
            let Ok(record) = serde_json::from_slice::<Record>(line) else {
                unreadable += 1;
                continue;
            };
            let Some((id, m)) = measure(&record.p, record.got) else {
                unreadable += 1;
                continue;
            };
            let Some(member) = self.members.get_mut(&record.c) else { continue };
            if member.points.contains_key(&id) {
                continue;
            }
            member.insert(id, m);
        }
        if unreadable > 0 {
            eprintln!("War driving: skipped {unreadable} unreadable line(s) in {}", path.display());
        }
        Ok(())
    }

    fn id_of(&self, key: &str) -> Result<String, Refusal> {
        self.keys.get(&key_hash(key)).cloned().ok_or(Refusal::UnknownKey)
    }

    /// Does this secret key belong to a contributor?
    pub fn authenticate(&self, key: &str) -> Result<(), Refusal> {
        self.id_of(key).map(|_| ())
    }

    /// Does this secret key belong to a contributor who may still add and change things?
    pub fn may_write(&self, key: &str) -> Result<(), Refusal> {
        let id = self.id_of(key)?;
        if self.members[&id].info.blocked { Err(Refusal::Blocked) } else { Ok(()) }
    }

    fn check_nickname(&self, nickname: Option<&str>, own_id: Option<&str>) -> Result<(), Refusal> {
        let Some(name) = nickname else { return Ok(()) };
        if !good_nickname(name) {
            return Err(Refusal::BadNickname);
        }
        let lower = name.to_lowercase();
        let taken = self.members.values().any(|m| {
            Some(m.info.id.as_str()) != own_id && m.info.nickname.as_ref().is_some_and(|n| n.to_lowercase() == lower)
        });
        if taken { Err(Refusal::NicknameTaken) } else { Ok(()) }
    }

    fn contributor_bytes(&self) -> Vec<u8> {
        let mut contributors: Vec<Contributor> = self.members.values().map(|m| m.info.clone()).collect();
        contributors.sort_by(|a, b| a.id.cmp(&b.id));
        serde_json::to_vec(&ContributorFile { contributors }).expect("plain data")
    }

    fn write_contributors(&mut self, bytes: &[u8]) -> Result<(), Refusal> {
        std::fs::create_dir_all(&self.dir)
            .and_then(|()| replace_file(&self.dir.join(CONTRIBUTORS), bytes))
            .map_err(disk)?;
        self.used = self.used - self.contributors_size + bytes.len() as u64;
        self.contributors_size = bytes.len() as u64;
        Ok(())
    }

    /// Changes a contributor and saves; nothing changes if the file cannot be written.
    fn change(&mut self, id: &str, edit: impl FnOnce(&mut Contributor)) -> Result<(), Refusal> {
        let member = self.members.get_mut(id).ok_or(Refusal::UnknownKey)?;
        let old = member.info.clone();
        edit(&mut member.info);
        let bytes = self.contributor_bytes();
        self.write_contributors(&bytes).inspect_err(|_| {
            if let Some(member) = self.members.get_mut(id) {
                member.info = old;
            }
        })
    }

    /// Makes a contributor and gives back its ID and secret key. The key cannot be asked for again.
    pub fn register(&mut self, nickname: Option<&str>) -> Result<(String, String), Refusal> {
        self.check_nickname(nickname, None)?;
        let (id, key) = (random_hex::<16>(), random_hex::<32>());
        let hash = key_hash(&key);
        let info = Contributor { id: id.clone(), key_hash: hash.clone(), nickname: nickname.map(str::to_string), blocked: false };
        self.members.insert(id.clone(), Member::new(info));
        let bytes = self.contributor_bytes();
        let saved = if self.used - self.contributors_size + bytes.len() as u64 > self.limit {
            Err(Refusal::StorageFull)
        } else {
            self.write_contributors(&bytes)
        };
        if let Err(refusal) = saved {
            self.members.remove(&id);
            return Err(refusal);
        }
        self.keys.insert(hash, id.clone());
        Ok((id, key))
    }

    pub fn rename(&mut self, key: &str, nickname: Option<&str>) -> Result<(), Refusal> {
        self.may_write(key)?;
        let id = self.id_of(key)?;
        self.check_nickname(nickname, Some(&id))?;
        self.change(&id, |c| c.nickname = nickname.map(str::to_string))
    }

    /// Stores a batch. Points already stored are confirmed again and counted once; a point that is not believed is
    /// refused with its reason. When the new points do not fit in the day's allowance or the storage limit, the
    /// whole batch is refused, so that the sender keeps it.
    pub fn add(&mut self, key: &str, points: Vec<Point>, now_ms: u64) -> Result<Added, Refusal> {
        self.may_write(key)?;
        let id = self.id_of(key)?;
        let member = &self.members[&id];
        let day = now_ms / DAY_MS;
        // Checked in the order of time, whatever order they were sent in.
        let mut order: Vec<usize> = (0..points.len()).collect();
        order.sort_by_key(|&i| points[i].t);
        let mut reasons: Vec<Option<&'static str>> = vec![None; points.len()];
        let mut new: Vec<(usize, u128, Measured)> = Vec::new();
        let mut new_ids = HashSet::new();
        let mut new_trips: HashMap<u128, Trip> = HashMap::new();
        for i in order {
            let p = &points[i];
            let Some((point_id, m)) = measure(p, now_ms) else {
                reasons[i] = Some("format");
                continue;
            };
            if member.points.contains_key(&point_id) || new_ids.contains(&point_id) {
                continue;
            }
            if let Some(reason) = out_of_range(p, now_ms) {
                reasons[i] = Some(reason);
                continue;
            }
            if jumps([member.trips.get(&m.trip), new_trips.get(&m.trip)], (m.t, point_id), m.lat, m.lon) {
                reasons[i] = Some("speed");
                continue;
            }
            new_ids.insert(point_id);
            new_trips.entry(m.trip).or_default().insert((m.t, point_id), (m.lat, m.lon));
            new.push((i, point_id, m));
        }
        if !new.is_empty() {
            let mut lines = Vec::new();
            for (i, ..) in &new {
                let mut p = points[*i].clone();
                p.node = p.node.map(|n| n.to_ascii_lowercase());
                serde_json::to_writer(&mut lines, &RecordOut { c: &id, got: now_ms, p: &p }).map_err(|e| disk(e.into()))?;
                lines.push(b'\n');
            }
            if self.used + lines.len() as u64 > self.limit {
                return Err(Refusal::StorageFull);
            }
            let grown = std::fs::create_dir_all(&self.dir)
                .and_then(|()| append_lines(&self.dir.join(file_name(day)), &lines))
                .map_err(disk)?;
            self.used += grown;
            let public_now = self.is_public(now_ms);
            let member = self.members.get_mut(&id).expect("looked up above");
            for (_, point_id, m) in new {
                if public_now {
                    add_to_totals(&mut self.totals, &m);
                } else {
                    self.pending.insert((m.got, id.clone(), point_id));
                }
                member.insert(point_id, m);
            }
        }
        let mut added = Added::default();
        for (p, reason) in points.into_iter().zip(reasons) {
            match reason {
                Some(reason) => added.refused.push((p.id, reason)),
                None => added.accepted.push(p.id),
            }
        }
        Ok(added)
    }

    /// Removes the points of a contributor (of one trip, or all) from the files, memory and map.
    fn remove_points(&mut self, id: &str, trip: Option<u128>) -> Result<usize, Refusal> {
        let mut removed = 0;
        let result = self.rewrite_without(id, trip, &mut removed);
        // Also after a failure half way: some files may already be rewritten.
        if removed > 0 {
            self.rebuild_totals();
        }
        result.map(|()| removed)
    }

    fn rewrite_without(&mut self, id: &str, trip: Option<u128>, removed: &mut usize) -> Result<(), Refusal> {
        let wanted = |t: u128| trip.is_none_or(|w| w == t);
        let member = self.members.get(id).ok_or(Refusal::UnknownKey)?;
        let days: BTreeSet<u64> = member.points.values().filter(|m| wanted(m.trip)).map(|m| m.got / DAY_MS).collect();
        for day in days {
            let path = self.dir.join(file_name(day));
            let bytes = std::fs::read(&path).map_err(disk)?;
            let mut kept = Vec::with_capacity(bytes.len());
            for line in bytes.split(|&b| b == b'\n').filter(|l| !l.is_empty()) {
                // An unreadable line is dropped too: nobody could ever ask for it to be deleted.
                let Ok(record) = serde_json::from_slice::<Record>(line) else { continue };
                if record.c == id && parse_id(&record.p.trip).is_none_or(wanted) {
                    continue;
                }
                kept.extend_from_slice(line);
                kept.push(b'\n');
            }
            if kept.is_empty() { std::fs::remove_file(&path) } else { replace_file(&path, &kept) }.map_err(disk)?;
            self.used = (self.used + kept.len() as u64).saturating_sub(bytes.len() as u64);
            let member = self.members.get_mut(id).expect("looked up above");
            let gone: Vec<u128> =
                member.points.iter().filter(|(_, m)| m.got / DAY_MS == day && wanted(m.trip)).map(|(&p, _)| p).collect();
            *removed += gone.len();
            for point in gone {
                member.remove(point);
            }
        }
        Ok(())
    }

    /// Deletes one's own data: one trip, or everything including the nickname. The key keeps working, and a block
    /// stays.
    pub fn delete(&mut self, key: &str, trip: Option<&str>) -> Result<usize, Refusal> {
        let id = self.id_of(key)?;
        let trip = match trip {
            // A trip that cannot exist must never be read as "everything".
            Some(text) => match parse_id(text) {
                Some(trip) => Some(trip),
                None => return Ok(0),
            },
            None => None,
        };
        let removed = self.remove_points(&id, trip)?;
        if trip.is_none() && self.members[&id].info.nickname.is_some() {
            self.change(&id, |c| c.nickname = None)?;
        }
        Ok(removed)
    }

    /// Every contributor, those with most points first.
    pub fn admin_list(&self) -> Vec<AdminEntry> {
        let mut list: Vec<AdminEntry> = self
            .members
            .values()
            .map(|m| AdminEntry {
                id: m.info.id.clone(),
                nickname: m.info.nickname.clone(),
                points: m.points.len(),
                blocked: m.info.blocked,
            })
            .collect();
        list.sort_by(|a, b| b.points.cmp(&a.points).then_with(|| a.id.cmp(&b.id)));
        list
    }

    pub fn admin_rename(&mut self, id: &str, nickname: Option<&str>) -> Result<(), Refusal> {
        if !self.members.contains_key(id) {
            return Err(Refusal::UnknownKey);
        }
        self.check_nickname(nickname, Some(id))?;
        self.change(id, |c| c.nickname = nickname.map(str::to_string))
    }

    /// Removes a contributor and all its points; its key stops working.
    pub fn admin_delete(&mut self, id: &str) -> Result<usize, Refusal> {
        // The points go first: a contributor without points can be deleted again, points without one could not.
        let removed = self.remove_points(id, None)?;
        let member = self.members.remove(id).ok_or(Refusal::UnknownKey)?;
        let bytes = self.contributor_bytes();
        if let Err(refusal) = self.write_contributors(&bytes) {
            self.members.insert(id.to_string(), member);
            return Err(refusal);
        }
        self.keys.remove(&member.info.key_hash);
        Ok(removed)
    }

    pub fn admin_block(&mut self, id: &str, blocked: bool) -> Result<(), Refusal> {
        self.change(id, |c| c.blocked = blocked)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    pub(crate) const NOW: u64 = 1_795_000_000_000;
    const MINUTE: u64 = 60_000;
    const DAY: u64 = 86_400_000;
    const LIMIT: u64 = 500 << 20;

    /// A new empty folder, removed again when the test ends.
    pub(crate) struct Folder(pub PathBuf);

    impl Folder {
        pub(crate) fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!("maarse-wardriving-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Folder(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub(crate) fn hex_id(n: u64) -> String {
        format!("{n:032x}")
    }

    /// A good "heard" point near Randers.
    pub(crate) fn point(id: u64, trip: u64) -> Point {
        Point {
            id: hex_id(id),
            trip: hex_id(trip),
            t: NOW - MINUTE,
            lat: 56.123456,
            lon: 10.123456,
            pos: "radio".into(),
            acc_m: Some(8.0),
            kind: "heard".into(),
            node: Some(hex_id(0xa1)),
            snr: Some(-4),
            rssi: Some(-97),
            snr_up: None,
            radio: Radio { freq_khz: 869_618, bw_hz: 62_500, sf: 8, cr: 5, tx_dbm: 22 },
            equipment: Equipment { board: Some(3), antenna: "builtin".into(), gain_dbi: Some(3.0), placement: "inside".into(), note: String::new() },
            app: "android 0.5.0".into(),
        }
    }

    pub(crate) fn silent(id: u64, trip: u64) -> Point {
        Point { kind: "silent".into(), node: None, snr: None, rssi: None, snr_up: None, ..point(id, trip) }
    }

    fn open(folder: &Folder) -> Store {
        Store::open(&folder.0, LIMIT).unwrap()
    }

    fn count(store: &Store) -> usize {
        store.admin_list().iter().map(|c| c.points).sum()
    }

    fn files_text(folder: &Folder) -> String {
        std::fs::read_dir(&folder.0)
            .unwrap()
            .map(|e| String::from_utf8_lossy(&std::fs::read(e.unwrap().path()).unwrap()).into_owned())
            .collect()
    }

    #[test]
    fn a_good_point_is_accepted_and_counted_once() {
        let folder = Folder::new();
        let mut store = open(&folder);
        let (id, key) = store.register(None).unwrap();
        assert_eq!((id.len(), key.len()), (32, 64));
        assert!(!files_text(&folder).contains(&key), "only a hash of the key is stored");
        let batch = vec![point(1, 1), point(2, 1)];
        let expected = Added { accepted: vec![hex_id(1), hex_id(2)], refused: vec![] };
        assert_eq!(store.add(&key, batch.clone(), NOW).unwrap(), expected);
        // The reply was lost: the same points again are accepted and counted once.
        assert_eq!(store.add(&key, batch.clone(), NOW + MINUTE).unwrap(), expected);
        assert_eq!(count(&store), 2);
        // Even when the phone retries so late that the points would now be too old.
        assert_eq!(store.add(&key, batch.clone(), NOW + 40 * DAY).unwrap(), expected);
        // And after a restart.
        let mut store = open(&folder);
        assert_eq!(store.add(&key, batch, NOW + MINUTE).unwrap(), expected);
        assert_eq!(count(&store), 2);
        // Twice in one batch counts once too.
        let added = store.add(&key, vec![point(3, 1), point(3, 1)], NOW).unwrap();
        assert_eq!(added.accepted, vec![hex_id(3), hex_id(3)]);
        assert_eq!(count(&store), 3);
    }

    #[test]
    fn an_unknown_key_is_refused() {
        let folder = Folder::new();
        let mut store = open(&folder);
        store.register(None).unwrap();
        assert_eq!(store.authenticate("nope"), Err(Refusal::UnknownKey));
        assert_eq!(store.add("nope", vec![point(1, 1)], NOW), Err(Refusal::UnknownKey));
        assert_eq!(store.rename("nope", Some("Someone")), Err(Refusal::UnknownKey));
        assert_eq!(store.delete("", None), Err(Refusal::UnknownKey));
    }

    #[test]
    fn refuses_outside_denmark_bad_signal_future_old_and_too_fast() {
        let folder = Folder::new();
        let mut store = open(&folder);
        let (_, key) = store.register(None).unwrap();
        let mut bad = Vec::new();
        let mut next = 100;
        let mut refuse = |reason: &'static str, change: &dyn Fn(&mut Point)| {
            next += 1;
            let mut p = point(next, next);
            change(&mut p);
            bad.push((p, reason));
        };
        refuse("outside", &|p| p.lat = 54.399);
        refuse("outside", &|p| p.lat = 58.001);
        refuse("outside", &|p| p.lon = 7.499);
        refuse("outside", &|p| p.lon = 15.501);
        refuse("signal", &|p| p.snr = Some(33));
        refuse("signal", &|p| p.snr = Some(-33));
        refuse("signal", &|p| p.rssi = Some(0));
        refuse("signal", &|p| p.rssi = Some(-151));
        refuse("time", &|p| p.t = NOW + 5 * MINUTE + 1);
        refuse("time", &|p| p.t = NOW - 30 * DAY - 1);
        refuse("format", &|p| p.id = "xyz".into());
        refuse("format", &|p| p.trip = "12".into());
        refuse("format", &|p| p.node = Some("not a node".into()));
        refuse("format", &|p| p.pos = "guess".into());
        refuse("format", &|p| p.kind = "loud".into());
        refuse("format", &|p| p.equipment.antenna = "dish".into());
        refuse("format", &|p| p.equipment.placement = "moon".into());
        refuse("format", &|p| p.equipment.note = "x".repeat(61));
        refuse("format", &|p| p.app = "x".repeat(41));
        refuse("format", &|p| p.acc_m = Some(-1.0));

        let mut good = Vec::new();
        let mut accept = |change: &dyn Fn(&mut Point)| {
            next += 1;
            let mut p = point(next, next);
            change(&mut p);
            good.push(p);
        };
        // The limits themselves are inside; 60 and 40 characters are counted as characters.
        accept(&|p| (p.lat, p.lon) = (54.4, 7.5));
        accept(&|p| (p.lat, p.lon) = (58.0, 15.5));
        accept(&|p| (p.snr, p.rssi) = (Some(-32), Some(-150)));
        accept(&|p| (p.snr, p.rssi) = (Some(32), Some(-1)));
        accept(&|p| p.t = NOW + 5 * MINUTE);
        accept(&|p| p.t = NOW - 30 * DAY);
        accept(&|p| p.equipment.note = "æ".repeat(60));
        accept(&|p| p.app = "ø".repeat(40));
        accept(&|p| (p.acc_m, p.equipment.board, p.equipment.gain_dbi) = (None, None, None));

        let mut batch: Vec<Point> = bad.iter().map(|(p, _)| p.clone()).collect();
        batch.extend(good.clone());
        let added = store.add(&key, batch, NOW).unwrap();
        assert_eq!(added.accepted, good.iter().map(|p| p.id.clone()).collect::<Vec<_>>());
        assert_eq!(added.refused, bad.iter().map(|(p, r)| (p.id.clone(), *r)).collect::<Vec<_>>());
        assert_eq!(count(&store), good.len());
    }

    #[test]
    fn no_jump_faster_than_250_km_per_hour_in_a_trip() {
        let folder = Folder::new();
        let mut store = open(&folder);
        let (_, key) = store.register(None).unwrap();
        let at = |id, trip, t, north_m: f64| Point { t, lat: 56.0 + north_m / 110_570.0, ..point(id, trip) };
        let start = NOW - 10 * MINUTE;
        // 250 km/h is 4167 m a minute. Sent out of order: they are checked in the order of their time.
        let batch = vec![
            at(3, 1, start + 2 * MINUTE, 8_200.0),
            at(1, 1, start, 0.0),
            at(2, 1, start + MINUTE, 4_100.0),
            at(4, 1, start + 3 * MINUTE, 18_300.0), // 10 km in a minute
            at(5, 1, start + 4 * MINUTE, 12_000.0), // fine again after the refused one
            at(6, 2, start + 3 * MINUTE, 18_300.0), // another trip
        ];
        let added = store.add(&key, batch, NOW).unwrap();
        assert_eq!(added.refused, vec![(hex_id(4), "speed")]);
        assert_eq!(added.accepted.len(), 5);
        // Against what is already stored, also for a point that comes late and lies between two others.
        let added = store
            .add(&key, vec![at(7, 1, start + 30_000, 30_000.0), at(8, 1, start + 30_000, 2_050.0), at(9, 1, start - 1_000, 5_000.0)], NOW)
            .unwrap();
        assert_eq!(added.refused, vec![(hex_id(7), "speed"), (hex_id(9), "speed")]);
        assert_eq!(added.accepted, vec![hex_id(8)]);
        // Small differences between two fixes at the same moment are not a jump.
        let added = store.add(&key, vec![at(10, 1, start, 60.0), at(11, 3, start, 0.0), at(12, 3, start, 150.0)], NOW).unwrap();
        assert_eq!(added.refused, vec![(hex_id(12), "speed")]);
        // The check survives a restart.
        let mut store = open(&folder);
        let added = store.add(&key, vec![at(13, 1, start + 5 * MINUTE, 40_000.0)], NOW).unwrap();
        assert_eq!(added.refused, vec![(hex_id(13), "speed")]);
    }

    #[test]
    fn silent_needs_no_node_heard_does() {
        let folder = Folder::new();
        let mut store = open(&folder);
        let (_, key) = store.register(None).unwrap();
        let batch = vec![
            silent(1, 1),
            Point { node: None, ..point(2, 2) },
            Point { snr: None, ..point(3, 3) },
            // The signal strength may be unknown: a phone node's radio gives only the SNR.
            Point { rssi: None, ..point(4, 4) },
            Point { node: Some(hex_id(1)), ..silent(5, 5) },
            Point { snr: Some(1), ..silent(6, 6) },
            Point { rssi: Some(-9), ..silent(7, 7) },
        ];
        let added = store.add(&key, batch, NOW).unwrap();
        assert_eq!(added.accepted, vec![hex_id(1), hex_id(4)]);
        assert_eq!(added.refused, [2, 3, 5, 6, 7].map(|n| (hex_id(n), "format")));
    }

    #[test]
    fn there_is_no_daily_limit() {
        let folder = Folder::new();
        let mut store = open(&folder);
        let (_, key) = store.register(None).unwrap();
        for i in 0..60 {
            let batch: Vec<_> = (0..500).map(|n| Point { t: NOW - MINUTE, ..point(i * 500 + n, 1) }).collect();
            assert_eq!(store.add(&key, batch, NOW).unwrap().accepted.len(), 500);
        }
        assert_eq!(count(&store), 30_000);
    }

    const HOUR: u64 = 60 * MINUTE;

    /// What everybody can see: points in the cells, in the top list and rows of open data.
    fn public(store: &Store) -> (u32, usize, usize) {
        let cells = store.cells([7.5, 54.4, 15.5, 58.0], 250, None, None).iter().map(|c| c.points).sum();
        let month = date_text(NOW - MINUTE);
        let csv = store.csv(month[0..4].parse().unwrap(), month[5..7].parse().unwrap()).unwrap();
        (cells, store.top(NOW).points, csv.lines().count() - 1)
    }

    #[test]
    fn others_see_a_point_only_after_the_delay() {
        let folder = Folder::new();
        let mut store = open(&folder);
        store.set_delay(HOUR);
        let (_, key) = store.register(Some("Driver")).unwrap();
        store.add(&key, vec![point(1, 1)], NOW).unwrap();
        assert_eq!(public(&store), (0, 0, 0));
        assert!(store.top(NOW).all.is_empty());
        store.publish(NOW + 59 * MINUTE);
        assert_eq!(public(&store), (0, 0, 0));
        // A second point received half an hour later waits its own hour.
        store.add(&key, vec![Point { t: NOW, ..point(2, 1) }], NOW + 30 * MINUTE).unwrap();
        store.publish(NOW + HOUR);
        assert_eq!(public(&store), (1, 1, 1));
        assert_eq!(store.top(NOW).all.len(), 1);
        store.publish(NOW + 90 * MINUTE);
        assert_eq!(public(&store), (2, 2, 2));
        // A clock that steps back hides nothing again.
        store.publish(NOW);
        assert_eq!(public(&store), (2, 2, 2));
    }

    #[test]
    fn the_delay_holds_after_a_restart_and_a_deletion() {
        let folder = Folder::new();
        let mut store = open(&folder);
        store.set_delay(HOUR);
        let (_, key) = store.register(None).unwrap();
        store.add(&key, vec![point(1, 1), point(2, 2)], NOW).unwrap();
        let mut store = open(&folder);
        store.set_delay(HOUR);
        assert_eq!(public(&store), (0, 0, 0));
        store.publish(NOW + 10 * MINUTE);
        assert_eq!(store.delete(&key, Some(&hex_id(1))).unwrap(), 1);
        assert_eq!(public(&store), (0, 0, 0));
        store.publish(NOW + HOUR);
        assert_eq!(public(&store), (1, 1, 1));
    }

    #[test]
    fn the_owner_sees_their_own_points_at_once() {
        let folder = Folder::new();
        let mut store = open(&folder);
        store.set_delay(HOUR);
        let (_, anna) = store.register(None).unwrap();
        let (_, bo) = store.register(None).unwrap();
        store.add(&anna, vec![point(1, 1), point(2, 1)], NOW).unwrap();
        store.add(&bo, vec![point(3, 3)], NOW).unwrap();
        let own = store.mine(&anna, 0, 5000).unwrap();
        assert_eq!(own.points.iter().map(|p| p.point.id.clone()).collect::<Vec<_>>(), vec![hex_id(1), hex_id(2)]);
        assert!(own.points.iter().all(|p| p.got == NOW && !p.published));
        assert_eq!((own.next, own.more), (NOW + 1, false));
        store.publish(NOW + HOUR);
        assert!(store.mine(&anna, 0, 5000).unwrap().points.iter().all(|p| p.published));
        let none = store.mine(&anna, own.next, 5000).unwrap();
        assert_eq!((none.points.len(), none.next, none.more), (0, own.next, false));
        assert_eq!(store.mine("nope", 0, 5000).err(), Some(Refusal::UnknownKey));
        // Deleted points are gone from the owner's view too.
        store.delete(&anna, None).unwrap();
        assert!(store.mine(&anna, 0, 5000).unwrap().points.is_empty());
    }

    #[test]
    fn own_points_come_in_pages_without_losing_any() {
        let folder = Folder::new();
        let mut store = open(&folder);
        let (_, key) = store.register(None).unwrap();
        // Three batches, the last one a day later.
        for (i, got) in [NOW, NOW + MINUTE, NOW + DAY].into_iter().enumerate() {
            let batch: Vec<_> = (0..200).map(|n| Point { t: NOW - MINUTE, ..point(i as u64 * 200 + n, 1) }).collect();
            store.add(&key, batch, got).unwrap();
        }
        // A page never cuts a batch in two: the ones received in the same millisecond come together.
        let first = store.mine(&key, 0, 250).unwrap();
        assert_eq!((first.points.len(), first.next, first.more), (400, NOW + MINUTE + 1, true));
        let rest = store.mine(&key, first.next, 250).unwrap();
        assert_eq!((rest.points.len(), rest.next, rest.more), (200, NOW + DAY + 1, false));
    }

    #[test]
    fn storage_full_refuses_and_keeps_what_is_there() {
        let folder = Folder::new();
        let mut store = Store::open(&folder.0, 2_000).unwrap();
        let (_, key) = store.register(None).unwrap();
        assert_eq!(store.add(&key, vec![point(1, 1)], NOW).unwrap().accepted.len(), 1);
        let many: Vec<Point> = (1..20).map(|i| point(i, 1)).collect();
        assert_eq!(store.add(&key, many, NOW), Err(Refusal::StorageFull));
        assert_eq!(count(&store), 1);
        assert!(!files_text(&folder).contains(&hex_id(2)));
        // The stored one is still confirmed when it is sent again.
        assert_eq!(store.add(&key, vec![point(1, 1)], NOW).unwrap().accepted.len(), 1);
        // New contributors take room too.
        let mut registered = 0;
        while store.register(None).is_ok() {
            registered += 1;
            assert!(registered < 100);
        }
        assert_eq!(store.register(None), Err(Refusal::StorageFull));
        let size: u64 = std::fs::read_dir(&folder.0).unwrap().map(|e| e.unwrap().metadata().unwrap().len()).sum();
        assert!(size <= 2_000, "{size}");
        // The size is counted again after a restart.
        let mut store = Store::open(&folder.0, 2_000).unwrap();
        assert_eq!(store.register(None), Err(Refusal::StorageFull));
        // Deleting makes room.
        assert_eq!(store.delete(&key, None).unwrap(), 1);
        assert_eq!(store.add(&key, vec![point(30, 1)], NOW).unwrap().accepted.len(), 1);
    }

    #[test]
    fn delete_one_trip_then_all() {
        let folder = Folder::new();
        let mut store = open(&folder);
        let (_, key) = store.register(Some("Driver")).unwrap();
        let (_, other) = store.register(None).unwrap();
        // Two days, so two files.
        store.add(&key, vec![point(1, 0xaaaa), point(2, 0xbbbb)], NOW).unwrap();
        store.add(&key, vec![point(3, 0xaaaa)], NOW + DAY).unwrap();
        store.add(&other, vec![point(4, 0xaaaa)], NOW).unwrap();
        assert_eq!(store.delete(&key, Some(&hex_id(0xaaaa))).unwrap(), 2);
        assert_eq!(store.delete(&key, Some(&hex_id(0xaaaa))).unwrap(), 0);
        let text = files_text(&folder);
        assert!(!text.contains(&hex_id(1)) && !text.contains(&hex_id(3)), "deleted points leave the disk");
        assert!(text.contains(&hex_id(2)) && text.contains(&hex_id(4)), "the other trip and the other person stay");
        assert!(text.contains("Driver"), "deleting a trip keeps the nickname");
        let mut store = open(&folder);
        assert_eq!(count(&store), 2);
        assert_eq!(store.delete(&key, None).unwrap(), 1);
        assert_eq!(count(&store), 1);
        let text = files_text(&folder);
        assert!(!text.contains(&hex_id(2)) && !text.contains("Driver"), "everything, also the nickname");
        // The key still works, and a point can be sent again.
        assert_eq!(store.add(&key, vec![point(5, 1)], NOW).unwrap().accepted.len(), 1);
        assert_eq!(count(&open(&folder)), 2);
    }

    #[test]
    fn nicknames_are_unique_ignoring_case() {
        let folder = Folder::new();
        let mut store = open(&folder);
        let (_, ase) = store.register(Some("Åse K.")).unwrap();
        assert_eq!(store.register(Some("åse k.")), Err(Refusal::NicknameTaken));
        assert_eq!(store.register(Some("ÅSE K.")), Err(Refusal::NicknameTaken));
        let twenty = "æøåÆØÅ0123456789-_. ";
        assert_eq!(twenty.chars().count(), 20);
        store.register(Some(&"ø".repeat(20))).unwrap();
        store.register(Some("a1 -_.b")).unwrap();
        for bad in ["", "ab", &"a".repeat(21), " abc", "abc ", "ab!c", "a\tbc", "a\nbc", "<b>x", "=1+1", "a,bc", "\u{3164}\u{3164}\u{3164}"] {
            assert_eq!(store.register(Some(bad)), Err(Refusal::BadNickname), "{bad:?}");
        }
        let (_, anna) = store.register(None).unwrap();
        assert_eq!(store.rename(&anna, Some("åse K.")), Err(Refusal::NicknameTaken));
        assert_eq!(store.rename(&anna, Some("a!")), Err(Refusal::BadNickname));
        store.rename(&anna, Some("Anna")).unwrap();
        // One's own name in another case is not taken.
        store.rename(&ase, Some("åse k.")).unwrap();
        store.rename(&ase, None).unwrap();
        // Free again, also after a restart.
        let mut store = open(&folder);
        assert_eq!(store.register(Some("anna")), Err(Refusal::NicknameTaken));
        store.register(Some("Åse K.")).unwrap();
    }

    #[test]
    fn blocked_cannot_add_but_can_delete() {
        let folder = Folder::new();
        let mut store = open(&folder);
        let (id, key) = store.register(Some("Driver")).unwrap();
        store.add(&key, vec![point(1, 1)], NOW).unwrap();
        store.admin_block(&id, true).unwrap();
        let mut store = open(&folder);
        assert_eq!(store.add(&key, vec![point(2, 1)], NOW), Err(Refusal::Blocked));
        assert_eq!(store.rename(&key, Some("Other")), Err(Refusal::Blocked));
        assert!(store.admin_list()[0].blocked);
        assert_eq!(store.delete(&key, None).unwrap(), 1);
        // Deleting everything does not lift the block.
        assert_eq!(store.add(&key, vec![point(2, 1)], NOW), Err(Refusal::Blocked));
        store.admin_block(&id, false).unwrap();
        assert_eq!(store.add(&key, vec![point(2, 1)], NOW).unwrap().accepted.len(), 1);
    }

    #[test]
    fn the_admin_can_rename_and_delete() {
        let folder = Folder::new();
        let mut store = open(&folder);
        let (first, key) = store.register(Some("Rude word")).unwrap();
        let (second, _) = store.register(Some("Nice")).unwrap();
        store.add(&key, vec![point(1, 1), point(2, 1)], NOW).unwrap();
        assert_eq!(
            store.admin_list()[0],
            AdminEntry { id: first.clone(), nickname: Some("Rude word".into()), points: 2, blocked: false }
        );
        assert_eq!(store.admin_rename(&first, Some("nice")), Err(Refusal::NicknameTaken));
        assert_eq!(store.admin_rename(&second, Some("x")), Err(Refusal::BadNickname));
        store.admin_rename(&first, None).unwrap();
        assert_eq!(store.admin_list()[0].nickname, None);
        assert_eq!(store.admin_delete(&first).unwrap(), 2);
        assert_eq!(store.admin_delete(&first), Err(Refusal::UnknownKey));
        assert_eq!(store.admin_block(&first, true), Err(Refusal::UnknownKey));
        assert_eq!(store.authenticate(&key), Err(Refusal::UnknownKey));
        assert!(!files_text(&folder).contains(&first));
        assert_eq!(open(&folder).admin_list().len(), 1);
    }

    #[test]
    fn reopen_restores_everything_and_skips_a_torn_line() {
        let folder = Folder::new();
        let mut store = open(&folder);
        let (named, key) = store.register(Some("Driver")).unwrap();
        let (blocked, other) = store.register(None).unwrap();
        store.add(&key, vec![point(1, 1), silent(2, 1)], NOW).unwrap();
        store.add(&other, vec![point(3, 3)], NOW).unwrap();
        store.admin_block(&blocked, true).unwrap();
        let list = store.admin_list();
        drop(store);
        // The server stopped in the middle of a line, even in the middle of a letter.
        let file = std::fs::read_dir(&folder.0)
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.extension().is_some_and(|x| x == "jsonl"))
            .unwrap();
        let mut bytes = std::fs::read(&file).unwrap();
        bytes.extend_from_slice(b"not json\n{\"c\":\"");
        bytes.extend_from_slice(named.as_bytes());
        bytes.extend_from_slice(&[b'"', b',', 0xc3]);
        std::fs::write(&file, bytes).unwrap();
        std::fs::write(folder.0.join("contributors.json.tmp"), b"{half").unwrap();

        let mut store = open(&folder);
        assert_eq!(store.admin_list(), list);
        assert_eq!(store.register(Some("driver")), Err(Refusal::NicknameTaken));
        assert_eq!(store.add(&other, vec![point(4, 3)], NOW), Err(Refusal::Blocked));
        // The next line does not stick to the torn one.
        store.add(&key, vec![point(5, 1)], NOW).unwrap();
        assert_eq!(count(&open(&folder)), 4);
    }

    #[test]
    fn a_heard_point_may_say_how_well_the_node_heard_us() {
        let folder = Folder::new();
        let mut store = open(&folder);
        let (_, key) = store.register(None).unwrap();
        let batch = vec![
            Point { snr_up: Some(-3), ..point(1, 1) },
            Point { snr_up: Some(40), ..point(2, 2) },
            Point { snr_up: Some(1), ..silent(3, 3) },
            point(4, 4),
        ];
        let added = store.add(&key, batch, NOW).unwrap();
        assert_eq!(added.accepted, vec![hex_id(1), hex_id(4)]);
        assert_eq!(added.refused, vec![(hex_id(2), "signal"), (hex_id(3), "format")]);
        let csv = store.csv(2026, 11).unwrap();
        let rows: Vec<&str> = csv.lines().skip(1).collect();
        assert!(rows.iter().any(|r| r.ends_with(",-3")) && rows.iter().any(|r| r.ends_with(",")), "{rows:?}");
        // What a client sends without it is read as before, and sent back without it.
        let wire = serde_json::to_string(&point(5, 5)).unwrap();
        assert!(!wire.contains("snr_up"));
        assert_eq!(serde_json::from_str::<Point>(&wire).unwrap().snr_up, None);
    }

    const DENMARK: [f64; 4] = [7.5, 54.4, 15.5, 58.0];
    /// The header of the open data, as the wire format gives it.
    const HEADER: &str = "date,latitude,longitude,kind,node,snr_db,rssi_dbm,freq_khz,bw_hz,sf,cr,tx_dbm,board,antenna,gain_dbi,placement,position_source,note,snr_up_db";

    /// The centre of a 250 m cell, so that points a few metres apart are certainly in the same cell.
    fn middle() -> (f64, f64) {
        hex::centre(hex::cell_of(56.123456, 10.123456, 250.0), 250.0)
    }

    fn here(id: u64, snr: i32) -> Point {
        let (lat, lon) = middle();
        Point { lat, lon, snr: Some(snr), ..point(id, id) }
    }

    fn rounded(v: f64) -> f64 {
        (v * 10_000.0).round() / 10_000.0
    }

    /// The map draws a line to each node heard in a cell: the cell says how
    /// well each of them was heard, and the filters apply to that too.
    #[test]
    fn a_cell_says_how_well_each_node_was_heard() {
        let folder = Folder::new();
        let mut store = open(&folder);
        let (_, key) = store.register(None).unwrap();
        let with = |id: u64, node: u64, snr: i32, rssi: Option<i32>| Point { node: Some(hex_id(node)), rssi, ..here(id, snr) };
        let mut roof = with(2, 0xb2, 3, Some(-80));
        roof.equipment.placement = "roof".into();
        let points = vec![with(1, 0xa1, -10, Some(-110)), roof, with(3, 0xa1, -4, Some(-90)), with(4, 0xa1, -7, Some(-60)), with(5, 0xc3, -12, None)];
        store.add(&key, points, NOW).unwrap();

        let heard = |node: u64, snr: i32, rssi: Option<i32>, points: u32| NodeHeard { node: hex_id(node), snr, rssi, points };
        let cells = store.cells(DENMARK, 250, None, None);
        // The signal strength is the one measured with the best SNR.
        assert_eq!(cells[0].heard, vec![heard(0xa1, -4, Some(-90), 3), heard(0xb2, 3, Some(-80), 1), heard(0xc3, -12, None, 1)]);
        let inside = store.cells(DENMARK, 250, Some("inside"), None);
        assert_eq!(inside[0].heard, vec![heard(0xa1, -4, Some(-90), 3), heard(0xc3, -12, None, 1)]);
        // Read again from disk, the same.
        drop(store);
        assert_eq!(open(&folder).cells(DENMARK, 250, None, None)[0].heard, cells[0].heard);
    }

    #[test]
    fn a_cell_has_the_best_signal_and_the_last_date() {
        let folder = Folder::new();
        let mut store = open(&folder);
        let (_, key) = store.register(None).unwrap();
        let mut second = here(2, 3);
        second.node = Some(hex_id(0xb2).to_uppercase());
        second.t = NOW - 3 * DAY;
        second.equipment.antenna = "magnetic".into();
        second.equipment.placement = "roof".into();
        let mut quiet = silent(4, 4);
        (quiet.lat, quiet.lon) = middle();
        let far = Point { lat: 55.4, lon: 11.8, ..here(5, -20) };
        store.add(&key, vec![here(1, -10), second, here(3, -4), quiet, far], NOW).unwrap();

        let cells = store.cells(DENMARK, 250, None, None);
        assert_eq!(cells.len(), 2);
        let (lat, lon) = middle();
        // Sorted from south to north, so the far one comes first.
        let cell = &cells[1];
        assert_eq!((cell.lat, cell.lon), (rounded(lat), rounded(lon)));
        assert_eq!((cell.snr, cell.points, cell.silent), (Some(3), 4, 1));
        assert_eq!(cell.nodes, vec![hex_id(0xa1), hex_id(0xb2)]);
        assert_eq!(
            cell.equipment,
            vec![
                EquipmentCount { antenna: "builtin", placement: "inside", points: 3 },
                EquipmentCount { antenna: "magnetic", placement: "roof", points: 1 },
            ]
        );
        assert_eq!(cell.last, "2026-11-18");

        // Filters count only the points that match.
        let roof = store.cells(DENMARK, 250, Some("roof"), None);
        assert_eq!(roof.len(), 1);
        assert_eq!((roof[0].snr, roof[0].points, roof[0].silent, roof[0].last.as_str()), (Some(3), 1, 0, "2026-11-15"));
        assert_eq!(store.cells(DENMARK, 250, None, Some("builtin"))[1].snr, Some(-4));
        assert!(store.cells(DENMARK, 250, Some("roof"), Some("builtin")).is_empty());
        // Only the asked area, and every cell that reaches into it.
        assert_eq!(store.cells([11.0, 55.0, 12.0, 56.0], 250, None, None).len(), 1);
        assert_eq!(store.cells([lon + 0.001, lat, lon + 0.2, lat + 0.1], 250, None, None).len(), 1);
        assert!(store.cells([lon + 0.1, lat, lon + 0.2, lat + 0.1], 250, None, None).is_empty());
        // The larger radii.
        for radius in [1000, 5000] {
            let cells = store.cells(DENMARK, radius, None, None);
            assert_eq!(cells.iter().map(|c| c.points).sum::<u32>(), 5);
            assert_eq!(cells.len(), 2);
        }
        // The same after a restart.
        assert_eq!(open(&folder).cells(DENMARK, 250, None, None), cells);
    }

    #[test]
    fn deleted_points_leave_the_map() {
        let folder = Folder::new();
        let mut store = open(&folder);
        let (_, key) = store.register(None).unwrap();
        store.add(&key, vec![here(1, 5), here(2, -9)], NOW).unwrap();
        store.delete(&key, Some(&hex_id(1))).unwrap();
        let cells = store.cells(DENMARK, 250, None, None);
        assert_eq!((cells[0].snr, cells[0].points), (Some(-9), 1));
        store.delete(&key, None).unwrap();
        assert!(store.cells(DENMARK, 250, None, None).is_empty());
        assert_eq!(store.csv(2026, 11).unwrap(), format!("{CSV_HEADER}\r\n"));
    }

    #[test]
    fn silent_only_cells_have_no_snr() {
        let folder = Folder::new();
        let mut store = open(&folder);
        let (_, key) = store.register(None).unwrap();
        store.add(&key, vec![silent(1, 1)], NOW).unwrap();
        let cells = store.cells(DENMARK, 250, None, None);
        assert_eq!((cells[0].snr, cells[0].points, cells[0].silent), (None, 1, 1));
        assert!(cells[0].nodes.is_empty());
        assert!(serde_json::to_string(&cells).unwrap().contains("\"snr\":null"));
    }

    #[test]
    fn standing_still_counts_one_cell() {
        let folder = Folder::new();
        let mut store = open(&folder);
        let (_, key) = store.register(Some("Driver")).unwrap();
        let mut batch: Vec<Point> = (1..=50).map(|i| Point { trip: hex_id(1), ..here(i, 0) }).collect();
        // A silent point elsewhere earns nothing.
        batch.push(Point { lat: 55.4, lon: 11.8, ..silent(60, 60) });
        // Heard somewhere else last month (UTC).
        batch.push(Point { lat: 55.9, lon: 9.8, t: NOW - 20 * DAY, ..here(61, 0) });
        store.add(&key, batch, NOW).unwrap();
        let top = store.top(NOW);
        assert_eq!(top.month, vec![Ranked { nickname: "Driver".into(), cells: 1 }]);
        assert_eq!(top.all, vec![Ranked { nickname: "Driver".into(), cells: 2 }]);
        assert_eq!((top.contributors, top.points), (1, 52));
    }

    #[test]
    fn anonymous_are_counted_but_not_listed() {
        let folder = Folder::new();
        let mut store = open(&folder);
        let (_, nobody) = store.register(None).unwrap();
        let (blocked, bad) = store.register(Some("Blocked")).unwrap();
        let (_, quiet) = store.register(Some("Quiet")).unwrap();
        store.register(Some("Never drove")).unwrap();
        store.add(&nobody, vec![here(1, 0)], NOW).unwrap();
        store.add(&bad, vec![here(2, 0)], NOW).unwrap();
        store.add(&quiet, vec![silent(3, 3)], NOW).unwrap();
        store.admin_block(&blocked, true).unwrap();
        let top = store.top(NOW);
        assert_eq!((top.month.len(), top.all.len()), (0, 0));
        assert_eq!((top.contributors, top.points), (3, 3));
    }

    #[test]
    fn the_top_list_has_at_most_100_names_most_cells_first() {
        let folder = Folder::new();
        let mut store = open(&folder);
        for i in 0..101 {
            let (_, key) = store.register(Some(&format!("Driver {i:03}"))).unwrap();
            let mut batch = vec![here(1000 + i, 0)];
            if i == 100 {
                batch.push(Point { lat: 55.4, lon: 11.8, ..here(5000, 0) });
            }
            store.add(&key, batch, NOW).unwrap();
        }
        let top = store.top(NOW);
        assert_eq!((top.month.len(), top.all.len(), top.contributors), (100, 100, 101));
        assert_eq!(top.all[0], Ranked { nickname: "Driver 100".into(), cells: 2 });
        assert_eq!(top.all[1], Ranked { nickname: "Driver 000".into(), cells: 1 });
    }

    #[test]
    fn published_data_has_no_time_ids_or_names() {
        let folder = Folder::new();
        let mut store = open(&folder);
        let (contributor, key) = store.register(Some("Secretname")).unwrap();
        let mut p = point(0x1234567, 0x7654321);
        (p.lat, p.lon, p.t) = (56.987654321, 10.123456789, NOW - 12_345);
        p.app = "secretapp 1".into();
        p.acc_m = Some(7.123456);
        p.equipment.gain_dbi = Some(2.123456789);
        store.add(&key, vec![p], NOW).unwrap();
        let csv = store.csv(2026, 11).unwrap();
        let cells = serde_json::to_string(&store.cells(DENMARK, 250, None, None)).unwrap();
        for published in [&csv, &cells] {
            for secret in [hex_id(0x1234567), hex_id(0x7654321), contributor.clone(), key.clone()] {
                assert!(!published.contains(&secret), "{published}");
            }
            for secret in ["Secretname", "secretapp", "7.123456", &(NOW - 12_345).to_string()] {
                assert!(!published.contains(secret), "{published}");
            }
            // No number has more than four decimals.
            for part in published.split('.').skip(1) {
                assert!(part.chars().take_while(char::is_ascii_digit).count() <= 4, "{published}");
            }
        }
        assert!(!csv.contains(':') && !cells.contains('T'), "no time of day: {csv} {cells}");
        let mut lines = csv.split("\r\n");
        assert_eq!(lines.next(), Some(HEADER));
        assert_eq!(
            lines.next(),
            Some(format!("2026-11-18,56.9877,10.1235,heard,{},-4,-97,869618,62500,8,5,22,3,builtin,2.12,inside,radio,,", hex_id(0xa1)).as_str())
        );
        assert_eq!((lines.next(), lines.next()), (Some(""), None));
        let keys: serde_json::Value = serde_json::from_str(&cells).unwrap();
        let mut names: Vec<&str> = keys[0].as_object().unwrap().keys().map(String::as_str).collect();
        names.sort_unstable();
        assert_eq!(names, ["equipment", "heard", "last", "lat", "lon", "nodes", "points", "silent", "snr"]);
    }

    #[test]
    fn a_month_of_csv_holds_the_points_measured_in_it() {
        let folder = Folder::new();
        let mut store = open(&folder);
        let (_, key) = store.register(None).unwrap();
        let november = 1_793_491_200_000; // 2026-11-01 00:00 UTC
        let last_of_october = Point { t: november - 1, lat: 55.1, ..point(1, 1) };
        let first_of_november = Point { t: november, lat: 55.2, ..point(2, 2) };
        let north = Point { lat: 57.0, ..silent(3, 3) };
        // Received in November, the October one too.
        store.add(&key, vec![north, last_of_october, first_of_november], NOW).unwrap();
        let rows = |store: &Store, m| store.csv(2026, m).unwrap().lines().skip(1).map(str::to_string).collect::<Vec<_>>();
        let october = rows(&store, 10);
        assert_eq!(october.len(), 1);
        assert!(october[0].starts_with("2026-10-31,55.1000,"), "{october:?}");
        // Sorted by date and place, so the order of the rows says nothing about the order of a trip.
        let november = rows(&store, 11);
        assert_eq!(november.len(), 2);
        assert!(november[0].starts_with("2026-11-01,55.2000,"), "{november:?}");
        assert!(november[1].starts_with("2026-11-18,57.0000,10.1235,silent,,,,869618,"), "{november:?}");
        assert!(rows(&store, 9).is_empty() && rows(&store, 12).is_empty());
        assert!(rows(&open(&folder), 10) == october);
    }

    #[test]
    fn csv_escapes_formulas_quotes_and_newlines() {
        assert_eq!(csv_text("whip on the roof"), "whip on the roof");
        assert_eq!(csv_text(""), "");
        for start in ["=", "+", "-", "@", "\t=", "\r=", "  =", "\u{ff1d}", "\u{ff0b}", "\u{ff0d}", "\u{ff20}"] {
            let cell = csv_text(&format!("{start}1+1"));
            assert!(cell.trim_start_matches('"').starts_with('\''), "{start:?} gave {cell:?}");
        }
        assert_eq!(csv_text("=1+1"), "'=1+1");
        assert_eq!(csv_text("a \"big\" one"), "\"a \"\"big\"\" one\"");
        assert_eq!(csv_text("one, two"), "\"one, two\"");
        assert_eq!(csv_text("=HYPERLINK(\"x\",\"y\")"), "\"'=HYPERLINK(\"\"x\"\",\"\"y\"\")\"");
        // A spreadsheet that splits on semicolons ignores the quotes: no line break and no semicolon gets through.
        assert_eq!(csv_text("one\r\ntwo\n=3"), "one  two =3");
        assert_eq!(csv_text("a;=1+1"), "\"a,=1+1\"");

        let folder = Folder::new();
        let mut store = open(&folder);
        let (_, key) = store.register(None).unwrap();
        let mut p = point(1, 1);
        p.equipment.note = "=cmd|' /C calc'!A0,\"x\"\nnext".into();
        store.add(&key, vec![p], NOW).unwrap();
        let csv = store.csv(2026, 11).unwrap();
        assert_eq!(csv.lines().count(), 2, "{csv}");
        assert!(csv.ends_with(",radio,\"'=cmd|' /C calc'!A0,\"\"x\"\" next\",\r\n"), "{csv}");
    }

    #[test]
    fn a_damaged_contributor_file_is_an_error_not_an_empty_list() {
        let folder = Folder::new();
        std::fs::write(folder.0.join("contributors.json"), b"{broken").unwrap();
        assert!(Store::open(&folder.0, LIMIT).is_err());
    }
}
