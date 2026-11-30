# War driving, stage 2 (server) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `maarse-host` in server mode receives, checks, stores, aggregates and publishes war driving points.

**Architecture:** A new module `maarse-host/src/wardriving/` holds the data (no HTTP) in `store.rs`, the hexagon
arithmetic in `hex.rs` and the request handling in `api.rs`. `web.rs` only routes to it. Storage is append-only JSON
lines per day in the data folder; cell totals are kept in memory and rebuilt at start.

**Tech Stack:** Rust, serde/serde_json, sha2, rand_core, subtle (all already dependencies). No new crates.

**Spec:** `docs/superpowers/specs/2026-11-29-war-driving-online-design.md`

## Global Constraints

- English only; the product name is "Må:rse" where people read it.
- Server mode only. Settings are in the web interface and `settings.txt`, never command line flags.
- "Accept war driving uploads" is off by default; storage limit default 500 MB.
- Batch at most 500 points and 128 KB; at most 20,000 points a day per contributor.
- Inside Denmark 54.4–58.0 N, 7.5–15.5 E; SNR −32..32; RSSI −150..−1; time at most 5 minutes ahead and 30 days old;
  no jump faster than 250 km/h between points of one trip.
- Published: date never the time of day; positions rounded to four decimals; no contributor, point ID or trip ID;
  nicknames only in the top list. Data licence CC0.
- Work in your own git worktree. Only change files under `maarse-host/`, `docs/reference/` and, for new dashboard
  texts, `i18n/da.json`. Do not run `git commit`, `git stash`, `git checkout` or `git reset`: the changes are carried
  over to the main tree as a patch.

## Review Focus

- A repeated upload after a lost reply: the same points again must be accepted and counted once.
- The server restarts: totals, contributors, blocks and nicknames come back; a half-written last line is skipped.
- A CSV cell from free text (`note`) starting with `= + - @`, or containing quotes or newlines.
- A client that sends a huge or malformed body, a wrong or missing secret, or hammers registration.
- Behind a proxy: the limit per client address must use the forwarded address only from the trusted proxy.

## Wire format (the phone and web client in later stages depend on it exactly)

Point:

```json
{"id":"<32 hex>","trip":"<32 hex>","t":1795000000000,"lat":56.123456,"lon":10.123456,"pos":"radio|device",
 "acc_m":8.0,"kind":"heard|silent","node":"<32 hex>","snr":-4,"rssi":-97,
 "radio":{"freq_khz":869618,"bw_hz":62500,"sf":8,"cr":5,"tx_dbm":22},
 "equipment":{"board":3,"antenna":"builtin|stick|magnetic|outdoor|other","gain_dbi":3.0,
              "placement":"inside|roof|outside|on_foot","note":""},
 "app":"android 0.5.0"}
```

`acc_m`, `board`, `gain_dbi` may be null; `note` at most 60 characters; `node`, `snr`, `rssi` are null for `silent`
and required for `heard`; `app` at most 40 characters.

| Request | Success | Failures |
|---|---|---|
| `POST /api/public/wardriving/contributor` `{"nickname":null\|string}` | 200 `{"id":"<32 hex>","key":"<64 hex>"}` | 404 off, 409 `nickname taken`, 400, 429 |
| `PATCH /api/public/wardriving/contributor` (Bearer key) `{"nickname":…}` | 200 `{}` | 401, 403 blocked, 409 |
| `POST /api/public/wardriving/points` (Bearer) `{"points":[…]}` | 200 `{"accepted":["id"],"refused":[{"id":"…","reason":"…"}]}` | 401, 403, 404, 413, 429, 507 storage full |
| `DELETE /api/public/wardriving/mine[?trip=<id>]` (Bearer) | 200 `{"deleted":n}` | 401 |
| `GET /api/public/wardriving/cells?bbox=minlon,minlat,maxlon,maxlat&radius=250\|1000\|5000[&placement=][&antenna=]` | 200 `{"radius_m":250,"cells":[{"lat","lon","snr":int\|null,"points":n,"silent":n,"nodes":["…"],"equipment":[{"antenna","placement","points"}],"last":"YYYY-MM-DD"}]}` | 400, 404 |
| `GET /api/public/wardriving/top` | 200 `{"month":[{"nickname","cells"}],"all":[…],"contributors":n,"points":n}` | 404 |
| `GET /api/public/wardriving/points.csv?month=YYYY-MM` | 200 CSV | 400, 404 |

Errors are `{"error":"…"}`. All answers and the preflight carry CORS for any origin, allowing
`GET, POST, PATCH, DELETE, OPTIONS` and the headers `Authorization, Content-Type`. Delete stays possible when
uploads are switched off. Blocked contributors can still delete their data.

CSV header: `date,latitude,longitude,kind,node,snr_db,rssi_dbm,freq_khz,bw_hz,sf,cr,tx_dbm,board,antenna,gain_dbi,placement,position_source,note`

---

### Task 1: Hexagon arithmetic

**Files:** Create `maarse-host/src/wardriving/mod.rs`, `maarse-host/src/wardriving/hex.rs`; register the module in
`maarse-host/src/lib.rs`.

**Interfaces — Produces:**
`pub struct CellKey { pub band: i32, pub q: i64, pub r: i64 }` (Hash, Eq, Copy);
`pub fn cell_of(lat: f64, lon: f64, radius_m: f64) -> CellKey`;
`pub fn centre(key: CellKey, radius_m: f64) -> (f64, f64)` (lat, lon).

The arithmetic must equal `CarMap.cells` / `hexAt` in `android/app/src/main/java/dk/maarse/app/CarMap.kt`:
110570 m per degree latitude, 111320·cos(lat) per degree longitude evaluated at `floor(lat)+0.5`, pointed-top
hexagons.

- [ ] Write tests: `a_centre_lies_in_its_own_cell` (for a grid of places and the three radii,
  `cell_of(centre(k)) == k`); `two_places_30_m_apart_share_a_250_m_cell` at the cell's centre;
  `places_1_km_apart_do_not`; `matches_the_phone`: print the expected key and centre for (56.9000, 9.5000, 250) by
  working through the Kotlin formulas by hand in the test comment and assert them.
- [ ] Run `cargo test -p maarse-host wardriving::hex`, expect failure; implement; expect pass.

### Task 2: Store

**Files:** Create `maarse-host/src/wardriving/store.rs`.

**Interfaces — Produces:**
`Point`, `Radio`, `Equipment` (serde, field names as in the wire format);
`pub enum Refusal { UnknownKey, Blocked, NicknameTaken, BadNickname, TooMany, DailyLimit, StorageFull }`;
`pub struct Added { pub accepted: Vec<String>, pub refused: Vec<(String, &'static str)> }`;
`Store::open(dir: &Path, limit_bytes: u64) -> io::Result<Store>`;
`register(&mut self, nickname: Option<&str>) -> Result<(String, String), Refusal>` (id, key; only a hash of the key
is stored);
`rename(&mut self, key, nickname: Option<&str>)`; `add(&mut self, key, points: Vec<Point>, now_ms: u64) ->
Result<Added, Refusal>`; `delete(&mut self, key, trip: Option<&str>) -> Result<usize, Refusal>`;
`admin_list()`, `admin_rename(id, nickname)`, `admin_delete(id)`, `admin_block(id, bool)`.

Nickname: 3–20 characters (counted as characters, letters digits space `- _ .`, no leading or trailing space),
unique ignoring case.

- [ ] Tests, each with the spec's values: `a_good_point_is_accepted_and_counted_once` (same batch twice);
  `refuses_outside_denmark_bad_signal_future_old_and_too_fast` (one point per reason, the rest of the batch still
  accepted; the reason strings are `outside`, `signal`, `time`, `speed`, `format`);
  `silent_needs_no_node_heard_does`; `the_daily_limit_is_20000_points`; `storage_full_refuses_and_keeps_what_is_there`;
  `delete_one_trip_then_all`; `nicknames_are_unique_ignoring_case`; `blocked_cannot_add_but_can_delete`;
  `reopen_restores_everything_and_skips_a_torn_line`.
- [ ] Run, expect failure; implement; run, expect pass.

### Task 3: Aggregation and open data

**Files:** Modify `store.rs`.

**Interfaces — Produces:** `cells(&self, bbox: [f64; 4], radius_m: u32, placement: Option<&str>, antenna: Option<&str>)
-> Vec<Cell>`; `top(&self, now_ms) -> Top`; `csv(&self, year: i32, month: u32) -> String`. `Cell` and `Top`
serialize as in the table above. The top list counts distinct 250 m cells with at least one heard point, month =
calendar month in UTC, at most 100 names, anonymous contributors only in the totals.

- [ ] Tests: `a_cell_has_the_best_signal_and_the_last_date`; `silent_only_cells_have_no_snr`;
  `standing_still_counts_one_cell`; `anonymous_are_counted_but_not_listed`;
  `published_data_has_no_time_ids_or_names` (csv and cells JSON contain neither the point ID, trip ID, nickname,
  `T..:` time nor more than four decimals); `csv_escapes_formulas_quotes_and_newlines`.
- [ ] Run, expect failure; implement; run, expect pass.

### Task 4: HTTP, settings and limits

**Files:** Create `maarse-host/src/wardriving/api.rs`; modify `maarse-host/src/web.rs` (route
`/api/public/wardriving/` before the generic public handlers, server mode only, body read with the existing
`request_body` and a 128 KB cap), `maarse-host/src/settings.rs` and the settings page (follow how
"Public history (hours)" is defined, saved and shown): `Accept war driving uploads` (off),
`War driving storage limit (MB)` (500), `War driving trusted proxy` (empty; an IP address).

**Interfaces — Produces:** `pub fn handle(method: &str, target: &str, auth: Option<&str>, body: &[u8], client: IpAddr,
now_ms: u64) -> (&'static str /* status line */, &'static str /* content type */, Vec<u8>)`;
`pub fn client_address(peer: IpAddr, forwarded_for: Option<&str>, trusted: Option<IpAddr>) -> IpAddr` (the last
entry of `X-Forwarded-For`, only when the peer is the trusted proxy).
Limits per client address: 120 requests a minute, 10 registrations a day.

- [ ] Tests: `off_answers_404_but_delete_still_works`; `wrong_or_missing_key_is_401`; `a_batch_of_501_is_413`;
  `registration_is_limited_per_address`; `forwarded_address_only_from_the_trusted_proxy`;
  `errors_are_json`.
- [ ] Run, expect failure; implement; run `cargo test -p maarse-host`, expect all pass (also the old tests).

### Task 5: Admin and reference page

**Files:** Modify the server dashboard (the HTML that `web.rs` serves in server mode) and `web.rs`: a War driving
section listing contributors (nickname, points, blocked) with Rename, Delete (asks first) and Block, behind the
existing admin login: `GET /api/wardriving/contributors`, `POST /api/wardriving/contributor`
`{"id","action":"rename|delete|block|unblock","nickname"}`. Create `docs/reference/war-driving-api.md` with the wire
format and the limits from this plan, in the style of the other reference pages.

- [ ] Test: `admin_actions_need_a_login` following the existing admin tests.
- [ ] `cargo test -p maarse-host`, `cargo build --release -p maarse-host`, `python tools/docs_check.py`: all pass.
- [ ] Try it: run the built host in server mode with a temporary data folder and free ports, switch uploads on, and
  use curl for register → upload → cells → top → csv → delete. Report the requests and answers.
