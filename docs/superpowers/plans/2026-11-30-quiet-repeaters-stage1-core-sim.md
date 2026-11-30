# Quiet repeaters, stage 1: core rules, scan and simulator comparison

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task.

**Goal:** Quiet mode and the active scan in `maarse-core`, switched off by default, measured against today's rules in
the simulator.

**Architecture:** Frames and constants in a new module `maarse-core/src/scan.rs`; the router gets a `quiet` switch and
the scan behaviour; the simulator gets `neighbor_info: "quiet"`. Hosts and firmware are stage 2.

**Spec:** [2026-11-30-quiet-repeaters-scan-design.md](../specs/2026-11-30-quiet-repeaters-scan-design.md)

## Global Constraints

- Packet type stays `Hello` (12). Scan frames set bit 7 of the role byte; older nodes only note that the sender was heard.
- Ask: kind byte 1. Answer: kind byte 2, count, `count` x (`path id u16 BE | SNR i8`), then mail-waiting IDs.
- Answer delay 0.5 to 3 s, at most 4 askers per answer, one answer per 5 s; one ask per 10 s.
- Event hello: at most one a minute, no repeating series.
- A neighbour that is not moving counts for 13 h in quiet mode; a moving neighbour, or any neighbour of a moving node,
  keeps today's times.
- Boot scan 5 to 35 s after the first tick. Movement scan: 500 m and at least 60 s.
- Timed announce: 6 h for repeaters, anchors, relays; 12 h for clients.
- With `quiet` off every existing test and simulator number is unchanged.

## Review Focus

1. A repeater that dies: nodes must not believe in it for 13 h once it stops forwarding (Task 3).
2. Old and new nodes mixed: an old node must not read a scan frame as mail waiting (Task 1).
3. Many askers at once: one answer, bounded size, later askers served by the next answer (Task 2).
4. A client must never answer a scan (Task 2).
5. A moving node must not remember a repeater from far away for hours (Task 3).

---

### Task 1: Scan frames

**Files:** Create `maarse-core/src/scan.rs`; modify `maarse-core/src/lib.rs`.

**Produces:** `SCAN_FLAG: u8 = 0x80`; `enum Kind { Ask, Answer(heapless::Vec<(PathId, i8), 4>) }`;
`struct Frame<'a> { role: u8, flags: u8, bridge: u16, time: Option<(u32, u8)>, kind: Kind, mail: &'a [u8] }`;
`fn encode(&Frame, &mut heapless::Vec<u8, 32>)`; `fn decode(payload: &[u8]) -> Option<Frame>`;
`struct MoveTrigger` with `fn due(&mut self, lat_e7: i32, lon_e7: i32, now_ms: u64) -> bool` (true at the first call
after 500 m and 60 s; the first position only sets the start).

- [ ] Tests: `ask_round_trips`, `answer_round_trips_with_four_askers`, `plain_hello_is_not_a_scan_frame`,
  `truncated_frames_are_rejected`, `an_old_node_sees_an_unknown_role` (`Role::from_u8(payload[0]) == None`),
  `move_trigger_needs_distance_and_time`.
- [ ] Run `cargo test -p maarse-core scan::` (fails), implement, run again (passes).

### Task 2: Router: quiet sending and scanning

**Files:** Modify `maarse-core/src/router.rs`, `maarse-core/src/diag.rs`.

**Consumes:** Task 1.

**Produces:** `Router::quiet: bool`; `Router::scan(&mut self, now_ms) -> Actions`;
`Router::after_announce(&mut self, now_ms) -> Actions`;
`Action::ScanAnswer { from: Address, role: Role, snr_db: i8, up_snr_db: Option<i8> }`;
`Neighbor::mobile: bool`, `Neighbor::up_snr: Option<i8>`; `NeighborTable::forget(id)`;
constants `SCAN_EVERY_MS = 10_000`, `ANSWER_EVERY_MS = 5_000`, `EVENT_HELLO_EVERY_MS = 60_000`.

- [ ] Tests: `quiet_sends_one_boot_scan_then_nothing_for_a_day`, `a_repeater_answers_a_scan_with_how_well_it_heard`,
  `one_answer_serves_several_askers_and_at_most_one_per_five_seconds`, `a_client_does_not_answer`,
  `scan_is_limited_to_one_per_ten_seconds`, `an_old_style_node_ignores_scan_frames`,
  `an_event_sends_one_hello_at_most_once_a_minute`, `new_mail_waiting_sends_one_hello`,
  `after_announce_says_mail_is_waiting`.
- [ ] Run `cargo test -p maarse-core` (new tests fail), implement, all pass.

### Task 3: Router: what is remembered

**Files:** Modify `maarse-core/src/router.rs`.

**Produces:** `FIXED_WINDOW_MS: u64 = 13 * 3600 * 1000`.

- [ ] Tests: `quiet_remembers_a_fixed_repeater_for_thirteen_hours`, `a_moving_neighbour_keeps_the_short_time`,
  `a_moving_node_keeps_the_short_times`, `without_quiet_the_windows_are_as_before`,
  `a_silent_next_hop_is_forgotten_and_scanned_for`, `a_path_request_without_a_forwarder_scans`.
- [ ] Implement; `cargo test -p maarse-core` passes.

### Task 4: Simulator

**Files:** Modify `maarse-sim-wasm/src/engine.rs`, `scenario.rs`.

**Produces:** `neighbor_info: "quiet"`; summary keys `scans`, `scan_answers`, `own_airtime_s` (hellos, scans,
announces a node sent itself).

- [ ] In quiet mode: `router.hello` and `router.quiet` on; announce intervals per role; hosts announce on radio at the
  interval (backbone every 10 min as before, passed to radio once per interval); no 10-minute bridge announce;
  `after_announce` after each announce; mobile nodes call `scan` through `MoveTrigger`.
- [ ] `cargo test -p maarse-sim-wasm`; `python tools/build_denmark_sim.py`; `node tools/sim-experiments/regress.mjs`
  unchanged from before the change.

### Task 5: Comparison

**Files:** Create `tools/sim-experiments/quiet.mjs`; add a section to `docs/denmark/README.md`.

- [ ] Scenarios national, busy, forest, town, car, outage (as `regress.mjs`) plus `mail` (handhelds off 30 min, mail
  written meanwhile; minutes from switching on to arrival) and `idle` (no traffic: own airtime per node per day).
  Variants: `today` (hello, hosts every 10 min) and `quiet`.
- [ ] Run, record the table, show it to the user before stage 2 is switched on anywhere.
