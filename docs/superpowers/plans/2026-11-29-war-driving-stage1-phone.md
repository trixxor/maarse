# War driving, stage 1 (measuring on the phone) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax for tracking.

**Goal:** A person sets up their equipment, starts and stops war driving on the phone or in the car after a warning,
and every point is saved on the phone with all the facts the server needs.

**Architecture:** The rules and the point's wire format are plain Kotlin (`WarDrive.kt`) with unit tests; saved
points are JSON lines in the app's folder (`TripStore.kt`); `Mapping.kt` stays the loop that measures.

**Tech Stack:** Kotlin, Jetpack Compose, Android for Cars App Library, org.json, JUnit 4.

**Spec:** `docs/superpowers/specs/2026-11-29-war-driving-online-design.md`

## Global Constraints

- English in code; every visible text in `i18n/da.json`; the name is "War driving".
- A measurement is at most 15 s old, once per packet; a phone position at most 10 s old; radio as the node only.
- Only repeaters (role 1) and anchors (role 3) that are not a person count, locally and in saved points.
- No automatic start. Every start shows the warning, with Start and Cancel:
  "Everything measured from here on, including this starting point, is published for everyone to see, together with
  your radio and antenna. Anyone may use it for anything (CC0). Move away first if you do not want to start here."
- Ping off by default; when on, only after moving 200 m since the last one.
- The point's JSON is the wire format in `2026-11-29-war-driving-stage2-server.md`. Nothing is uploaded in this stage.
- Silent points wait: the protocol has no question that every repeater in range answers.
- The web client follows in stage 5.

## Review Focus

- The app is killed during a trip: saved points survive; the trip does not resume by itself.
- Roles not yet known just after connecting: no points, and the page says how many repeaters are known.
- The radio's settings have not arrived yet: no point is saved with made-up values.
- The radio disconnects or the mode changes during a trip: measuring stops giving points.
- A torn or foreign line in the saved file.

---

### Task 1: Points and rules

**Files:** Create `WarDrive.kt`, `WarDriveTest.kt` (in `android/app/src/{main,test}/java/dk/maarse/app/`).

**Interfaces — Produces:** `object WarDrive` with `PING_MOVE_M = 200.0`, `Antenna`, `Placement` (each with `wire`),
`Radio(freqKhz, bwHz, sf, cr, txDbm)`, `Equipment(board: Int?, antenna, gainDbi: Double?, placement, note)`,
`Point(id, trip, t, lat, lon, from: PositionSource.From, accM: Double?, node, snr, rssi, radio, equipment, app)`,
`fun fixedNodes(list: List<Neighbor>, nodes: Collection<NodeEntry>): Map<Neighbor, String>`,
`fun pingDue(last: CarMap.Geo?, here: CarMap.Geo): Boolean`, `fun newId(): String`,
`fun json(p: Point): JSONObject`, `fun parse(o: JSONObject): Point?`.

- [x] Tests: `onlyRepeatersAndAnchorsThatAreNotPeopleCount`, `pingOnlyAfterMoving200Metres`,
  `aPointHasTheWireFormatAndSurvivesIt`, `idsAre32HexAndDiffer`.
- [x] Run (fail), implement, run (pass).

### Task 2: Saved points

**Files:** Create `TripStore.kt`, `TripStoreTest.kt`.

**Interfaces — Produces:** `class TripStore(file: File)` with `add(p)`, `all(): List<WarDrive.Point>`,
`trip(id): List<WarDrive.Point>`, `remove(ids: Set<String>)`, `deleteTrip(id)`.

- [x] Tests: `pointsSurviveReopening`, `aTornOrForeignLineIsSkipped`, `removeAndDeleteTrip`.
- [x] Run (fail), implement, run (pass).

### Task 3: Equipment, and what the radio says

**Files:** Modify `Proto.kt` (`Cmd.otaStatus()` = 0x1b if missing; `Ev.Board(board: Int)` from 0x9b),
`Node.kt` (flows `board` and `radioCfg`, asked on connect as radio node, cleared on disconnect),
`Store.kt` (`var equipment: WarDrive.Equipment?`, stored without the board).

- [x] Test: `theBoardAnswerIsDecoded` in the existing protocol tests.

### Task 4: Measuring

**Files:** Modify `Mapping.kt`, `History.kt`, `Drive.kt`.

- `Mapping.start` returns `Start { OK, NO_RADIO_NODE, NO_SETUP, NO_LOCATION }`; a new trip ID each time.
- Each measurement: fixed nodes only; saved to the map (`History`) and, with radio settings known, to `TripStore`.
- Ping only when `pingDue`. The report is written from the saved points of the latest trip, with columns
  `time,latitude,longitude,snr_db,quality,rssi_dbm,node`.
- History's once-a-minute points: fixed nodes only.

- [x] Update `DriveTest.theReportListsEverySpotWithItsQuality` for the new columns; run (fail); implement; pass.

### Task 5: The car

**Files:** Modify `CarScreen.kt`, `CarPages.kt`.

- Remove the automatic start switch, `CarSettings.autoMapping` and its stored value.
- The record button: running → stop. Otherwise: no setup → a page "Set up War driving on the phone first" with an
  "Open on the phone" action; else the warning page with Start and Cancel.
- [x] Try on the phone with the head unit whether the app may open its setup page from the car (look for a blocked
  background activity start in logcat). If not, post a notification that opens it. Record the result here.
  **Result (2026-11-29, S25, Android 17, Desktop Head Unit):** allowed (`BAL_ALLOW_VISIBLE_WINDOW`), the setup
  page opened on the phone. A notification is posted as well. Not tried in a real car.

### Task 6: The phone

**Files:** Create `ui/WarDrivingPage.kt`; modify `ui/Map.kt` (Start/Stop and a "War driving settings" button while
the layer is on), the pages' navigation, `i18n/da.json`.

- The page: antenna, gain ("don't know" allowed), placement, note (60), what the radio reports (board, frequency,
  spreading factor, power), repeaters known, ping, Start/Stop with the warning dialog, points saved this trip.
- Starting asks for the location permission when the phone's position may be used and is not yet allowed.
- [x] `python tools/i18n_check.py` passes; unit tests pass; checked on the phone and in the head unit.

### Task 7: Documentation

- [x] `docs/GUIDE.md` (war driving section, no automatic start, only repeaters and anchors, nothing uploaded yet);
  `python tools/docs_check.py` passes.
