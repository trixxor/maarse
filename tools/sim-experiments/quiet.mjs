// Quiet repeaters against today's hellos (docs/superpowers/specs/2026-11-30-quiet-repeaters-scan-design.md).
//
//   today  Trickle hellos (up to 4 min on repeaters), announce every 12 h, hosts every 10 min
//   quiet  no timed hellos, active scan, announce every 6 h on nodes that forward, hosts too on the radio
//
// Both learn about neighbours from packets only (no_link_oracle), and send with the radios' preamble (16 symbols) and
// 34 bytes of session overhead on a text message. Usage:
//   node tools/sim-experiments/quiet.mjs                 all scenarios
//   ONLY=car,mail node tools/sim-experiments/quiet.mjs   some of them
//   EXTRA='{"key":value}' node ...                       extra scenario settings
//   SEEDS=4 node ...                                     four times as many random networks (steadier numbers)
import { createRequire } from "module";
import { readFileSync } from "fs";
import { fileURLToPath } from "url";
import path from "path";
const require = createRequire(import.meta.url);
const dir = path.join(path.dirname(fileURLToPath(import.meta.url)), "..", "..", "docs", "denmark");
globalThis.window = globalThis;
require(path.join(dir, "dk-land.js")); require(path.join(dir, "dk-towns.js"));
const DK = require(path.join(dir, "scenarios.js"));
const { load } = require(path.join(dir, "maarse-sim.js"));
const { Sim } = await load(readFileSync(path.join(dir, "maarse_sim_wasm.wasm")));
const extra = process.env.EXTRA ? JSON.parse(process.env.EXTRA) : {};
const only = process.env.ONLY ? process.env.ONLY.split(",") : null;
const VARIANTS = { today: "hello", quiet: "quiet" };

/// The settings everything is measured with, as regress.mjs.
function best(sc, info) {
  Object.assign(sc, {
    trace: false, neighbor_info: info, no_link_oracle: true, announce_s: 43200, announce_warmup_s: 600,
    contact_capacity: 256, pinned_capacity: 32, contact_policy: "used",
    auto_bridge: "named", bridge_boundary: true, bridge_p: -0.25,
    mail: "post", trunk_mesh_channel: true, mail_bundle: true, trunk_summary: true, path_ring: 4, text_compress: true,
    preamble: 16, dm_overhead: 34,
  });
  Object.assign(sc.features, { pin_contacts: true, key_request: true, key_cache: true, host_anchor: true, bordercast: true, mobile_mode: true, auto_edge: true, host_announce: true });
  sc.traffic.start_s = Math.max(sc.traffic.start_s || 0, 700);
  Object.assign(sc, extra);
  return sc;
}
const auto = sc => { sc.features.auto_relay = true; sc.auto_relay_after_s = 120; return sc; };
const near = (sc, lat, lon, n, not) => sc.nodes.map((x, i) => [i, x]).filter(([i, x]) => x.kind === "handheld" && !not.includes(i))
  .sort((a, b) => DK.km([a[1].lat, a[1].lon], [lat, lon]) - DK.km([b[1].lat, b[1].lon], [lat, lon])).slice(0, n).map(([i]) => i);
const median = a => a.length ? a.slice().sort((x, y) => x - y)[Math.floor(a.length / 2)] : null;
const p90 = a => a.length ? a.slice().sort((x, y) => x - y)[Math.floor(a.length * 0.9)] : null;

function run(sc, secs) {
  const sim = new Sim(sc); sim.step(secs * 1000, 1e9); const s = sim.summary();
  const msgs = sim.call({ cmd: "msgs", from: 0, max: 100000 }).msgs;
  sim.free();
  return { s, msgs };
}
/// Mean over seeds of every number the runs return.
function avg(list, f) {
  // Scenarios that start at seed 1 get more of them with SEEDS.
  const times = Number(process.env.SEEDS || 1);
  const seeds = list.length > 1 && list[0] === 1 ? Array.from({ length: list.length * times }, (_, i) => i + 1) : list;
  const acc = {};
  for (const seed of seeds) for (const [k, v] of Object.entries(f(seed))) (acc[k] ||= []).push(v);
  return Object.fromEntries(Object.entries(acc).map(([k, v]) => { const n = v.filter(x => x != null); return [k, n.length ? n.reduce((a, b) => a + b, 0) / n.length : null]; }));
}
const usual = s => ({ shown: s.shown_pct, acked: s.acked_pct, latency_s: s.latency_median_ms / 1000, airtime_s: s.airtime_s,
  own_airtime_s: s.own_airtime_s, hellos: s.hellos, scans: s.scans, scan_answers: s.scan_answers });

const SCENARIOS = {
  national: info => avg([1, 2, 3], seed => {
    const sc = best(DK.PRESETS.normal.build(window.DK_LAND, window.DK_TOWNS, seed), info);
    Object.assign(sc.traffic, { friends: 8, friend_share: 0.9, direct_per_min: 12 });
    return usual(run(sc, 2500).s);
  }),
  busy: info => avg([1, 2], seed => {
    const sc = best(DK.PRESETS.normal.build(window.DK_LAND, window.DK_TOWNS, seed), info);
    Object.assign(sc.traffic, { friends: 8, friend_share: 0.9, direct_per_min: 30 });
    return usual(run(sc, 1800).s);
  }),
  // The same two hours in: the start-up wave is over, neighbour knowledge is old.
  later: info => avg([1, 2, 3], seed => {
    const sc = best(DK.PRESETS.normal.build(window.DK_LAND, window.DK_TOWNS, seed), info);
    Object.assign(sc.traffic, { friends: 8, friend_share: 0.9, direct_per_min: 6, start_s: 7200 });
    return usual(run(sc, 9000).s);
  }),
  forest: info => avg([1, 2, 3, 4, 5], seed => {
    const sc = DK.forest({ role: "handheld", seed, hillH: 25 });
    Object.assign(sc.nodes.find(n => n.label === "Relay on the hill"), { kind: "handheld" });
    return usual(run(auto(best(sc, info)), 3400).s);
  }),
  town: info => avg([1, 2, 3, 4, 5], seed => usual(run(auto(best(DK.city({ seed }), info)), 3400).s)),
  car: info => avg([1, 2, 3, 4, 5, 6, 7, 8], seed => usual(run(best(DK.PRESETS.e45.build(window.DK_LAND, window.DK_TOWNS, seed), info), 4300).s)),
  outage: info => avg([6, 7, 8], seed => {
    const OFF = 1200, ON = 4200, BACK = 6000;
    const sc = best(DK.generateDenmark({ seed, trunks: "multi" }, window.DK_LAND, window.DK_TOWNS), info);
    Object.assign(sc.traffic, { direct_per_min: 2, local_share: 0.9 });
    const rh = sc.nodes.findIndex(n => n.kind === "host" && (n.label || "").startsWith("Roenne"));
    const ch = sc.nodes.findIndex(n => n.kind === "host" && (n.label || "").startsWith("Copenhagen"));
    if (rh >= 0 && !sc.nodes[rh].internet) { sc.nodes[rh].internet = true; if (ch >= 0) sc.links.push({ a: rh, b: ch, kind: "tcp", up: true }); }
    const T = near(sc, 57.048, 9.92, 1, [])[0];
    const aal = near(sc, 57.048, 9.92, 3, [T]);
    const cph = near(sc, 55.68, 12.57, 2, [T, ...aal]);
    const brn = near(sc, 55.68, 12.57, 5, [T, ...aal, ...cph]).slice(2);
    brn.forEach((i, k) => Object.assign(sc.nodes[i], { lat: 55.10 + 0.01 * k, lon: 14.70 + 0.02 * k, region: "bornholm" }));
    const friends = [...aal, ...cph, ...brn];
    sc.events.push({ t_s: OFF, type: "kill", node: T }, { t_s: ON - 1, type: "move", node: T, area: { circle: [55.103, 14.705, 0], polygon: [] } }, { t_s: ON, type: "revive", nodes: [T] });
    let k = 0;
    for (let t = OFF + 100; t < ON; t += 120) sc.events.push({ t_s: t, type: "message", from: friends[k++ % friends.length], node: T });
    // The internet stays down well past the arrival, so the delay is the radio's.
    sc.events.push({ t_s: 1000, type: "internet_down" }, { t_s: BACK, type: "internet_up" });
    sc.events.sort((a, b) => a.t_s - b.t_s);
    const { s, msgs } = run(sc, BACK);
    const mine = msgs.filter(r => r[2] === T && friends.includes(r[1]) && r[3] < ON * 1000);
    const waits = mine.filter(r => r[4] != null && r[4] >= ON * 1000).map(r => (r[4] / 1000 - ON) / 60);
    return { shown: 100 * mine.filter(r => r[4] != null).length / Math.max(1, mine.length), wait_median_min: median(waits), wait_p90_min: p90(waits), airtime_s: s.airtime_s };
  }),
  // Mail: ten handhelds off for half an hour, friends write meanwhile; how long after switching on does it arrive?
  mail: info => avg([1, 2, 3], seed => {
    const OFF = 900, ON = 2700, END = 6300;
    const sc = best(DK.PRESETS.normal.build(window.DK_LAND, window.DK_TOWNS, seed), info);
    Object.assign(sc.traffic, { friends: 8, friend_share: 0.9, direct_per_min: 4 });
    const towns = [[57.048, 9.92], [56.16, 10.2], [55.4, 10.39], [55.68, 12.57], [55.48, 8.45]];
    const taken = [], pairs = [];
    for (const [lat, lon] of towns) {
      const four = near(sc, lat, lon, 4, taken); taken.push(...four);
      pairs.push([four[0], four[2]], [four[1], four[3]]);
    }
    for (const [to, from] of pairs) {
      sc.events.push({ t_s: OFF, type: "kill", node: to }, { t_s: ON, type: "revive", nodes: [to] });
      for (let t = OFF + 120; t < ON; t += 600) sc.events.push({ t_s: t + to % 60, type: "message", from, node: to });
    }
    sc.events.sort((a, b) => a.t_s - b.t_s);
    const { s, msgs } = run(sc, END);
    const mine = msgs.filter(r => pairs.some(([to, from]) => r[2] === to && r[1] === from) && r[3] >= OFF * 1000 && r[3] < ON * 1000);
    const waits = mine.filter(r => r[4] != null).map(r => (r[4] / 1000 - ON) / 60);
    return { shown: 100 * waits.length / Math.max(1, mine.length), wait_median_min: median(waits), wait_p90_min: p90(waits), airtime_s: s.airtime_s };
  }),
  // No messages: what the nodes send on their own, per radio and day (hours 1 to 6).
  idle: info => avg([1], seed => {
    const sc = best(DK.PRESETS.normal.build(window.DK_LAND, window.DK_TOWNS, seed), info);
    Object.assign(sc.traffic, { direct_per_min: 0, channel_per_min: 0 });
    const sim = new Sim(sc);
    sim.step(3600 * 1000, 1e9); const a = sim.summary();
    sim.step(6 * 3600 * 1000, 1e9); const b = sim.summary();
    sim.free();
    const day = x => x * 24 / 5 / b.radios;
    return { own_s_per_radio_day: day(b.own_airtime_s - a.own_airtime_s), all_s_per_radio_day: day(b.airtime_s - a.airtime_s), hellos: b.hellos, scans: b.scans, scan_answers: b.scan_answers };
  }),
};

const show = v => v == null ? "-" : Math.abs(v) >= 1000 ? v.toFixed(0) : v.toFixed(1);
for (const [name, f] of Object.entries(SCENARIOS)) {
  if (only && !only.includes(name)) continue;
  const t = Date.now();
  const res = Object.fromEntries(Object.entries(VARIANTS).map(([v, info]) => [v, f(info)]));
  console.log(`\n${name}  (${((Date.now() - t) / 1000).toFixed(0)} s)`);
  for (const k of Object.keys(res.today)) console.log(`  ${k.padEnd(22)} today ${show(res.today[k]).padStart(9)}   quiet ${show(res.quiet[k]).padStart(9)}`);
}
