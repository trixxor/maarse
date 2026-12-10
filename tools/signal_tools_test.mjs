// Tests the rules of antenna aiming, range walk and fox hunt in the web client (the <signal-tools> block): how often
// anything is sent, what counts as an answer, the dots of a walk and the summary. The same cases as
// SignalRulesTest.kt in the Android app.
//   node tools/signal_tools_test.mjs
import { readFileSync } from "fs";
import { fileURLToPath } from "url";
import path from "path";
import assert from "assert";

const here = path.dirname(fileURLToPath(import.meta.url));
const html = readFileSync(path.join(here, "..", "maarse-client", "index.html"), "utf8");
const a = html.indexOf("// <signal-tools>"), b = html.indexOf("// </signal-tools>");
assert(a > 0 && b > a, "the signal tools block was not found in index.html");
const R = new Function(html.slice(a, b) +
  "return { SIG, sigFloor, sigPct, sigWord, sigNearPct, sigBeepMs, sigMeter, sigWalk, sigWalkSummary, sigWalkCsv };")();

const rep = "a".repeat(32), other = "b".repeat(32), base = { lat: 56, lon: 10 };
const north = m => ({ lat: 56 + m / 111195, lon: 10 });
const near = (got, want, by = 2) => assert(Math.abs(got - want) <= by, `${got} is not about ${want}`);
let count = 0;
const test = (name, fn) => { fn(); count++; console.log("ok   " + name); };

test("signal scale", () => {
  assert.equal(R.sigPct(-13, 9), 0);
  assert.equal(R.sigPct(10, 9), 100);
  assert.equal(R.sigPct(20, 9), 100);
  assert.equal(R.sigPct(0, 9), 57);
  assert.equal(R.sigWord(R.sigPct(-8, 9)), "Weak");
  assert(R.sigNearPct(10, -50, 9) > R.sigNearPct(10, -80, 9), "close by, the strength in dBm tells the way");
  assert(R.sigNearPct(5, -95, 9) >= R.sigNearPct(4, -95, 9));
  assert(R.sigBeepMs(90) < R.sigBeepMs(10));
  assert.equal(R.sigBeepMs(100), 200);
});

test("aiming scans about every 10 s and keeps the best", () => {
  const m = R.sigMeter("aim", rep, "scan", 0);
  let scans = 0, last = -1e5;
  for (let t = 0; t < 60000; t += 1000) {
    if (!m.tick(t)) continue;
    assert(t - last >= 10000, "never more often than every 10 s");
    last = t; scans++;
    m.onScanStarted(true, t, { sf: 9 });
    m.onAnswer(other, 9, 9, -60, t + 1000);
    m.onAnswer(rep, scans === 2 ? 6 : 0, scans === 2 ? 4 : -3, -90, t + 1500);
  }
  assert.equal(scans, 6);
  assert.equal(m.best, R.sigPct(4, 9));
  assert.equal(m.reading.pct, R.sigPct(-3, 9), "the weakest direction");
  assert.equal(m.answers, 6);
});

test("silence is counted, a refused scan is not", () => {
  const m = R.sigMeter("aim", rep, "scan", 0);
  m.tick(0); m.onScanStarted(false, 0);
  assert(m.refused);
  assert.equal(m.tick(4000), null);
  assert(m.tick(5000));
  assert.equal(m.misses, 0);
  m.onScanStarted(true, 5000);
  m.tick(14000);
  assert.equal(m.misses, 1);
  assert.equal(m.trend, "none");
});

test("a radio that says nothing is not a miss", () => {
  const m = R.sigMeter("aim", rep, "scan", 0);
  m.tick(0); m.tick(9000);
  assert(m.mute);
  assert.equal(m.misses, 0);
});

test("the meter stops after 10 minutes", () => {
  const m = R.sigMeter("aim", rep, "scan", 0);
  let scans = 0;
  for (let s = 0; s <= 900; s++) if (m.tick(s * 1000)) { scans++; m.onScanStarted(true, s * 1000); }
  assert.equal(m.phase, "timeup");
  // A repeater has 30 answers saved and earns one every 15 s: 70 in ten minutes.
  assert(scans >= 50 && scans <= 70, String(scans));
});

test("fox hunt searches once and then pings", () => {
  const m = R.sigMeter("fox", rep, "trace", 0);
  assert.deepEqual(m.tick(0), { type: "trace", via: 1 });
  assert.equal(m.tick(30000), null, "nothing more while the search runs");
  m.onTrace([], [-2], [-6], 31000);
  assert.equal(m.phase, "run");
  assert.equal(m.reading.down, -6);
  assert.equal(m.reading.up, -2);
  assert.deepEqual(m.tick(32000), { type: "trace", via: 0 });
  m.onTrace([], [0], [2], 33000);
  assert.equal(m.trend, "warmer");
  assert.deepEqual(m.tick(43000), { type: "trace", via: 0 });
  m.onTrace([], [0], [-8], 44000);
  assert.equal(m.trend, "colder");
});

test("an unanswered search is not repeated by itself", () => {
  const m = R.sigMeter("fox", rep, "trace", 0);
  m.tick(0);
  let sent = 0;
  for (let s = 1; s <= 600; s++) if (m.tick(s * 1000)) sent++;
  assert.equal(sent, 0);
  assert.equal(m.phase, "notfound");
});

test("an answer through another radio stops the hunt", () => {
  const m = R.sigMeter("fox", rep, "trace", 0);
  m.tick(0);
  m.onTrace([7], [1, 2], [3, 4], 2000);
  assert.equal(m.phase, "relayed");
  assert.equal(m.tick(20000), null);
  assert.equal(m.reading, null);
});

test("range walk dots, summary and file", () => {
  const w = R.sigWalk(rep, "c".repeat(32), 0);
  assert.equal(w.tick(0, null), null, "no position, nothing sent");
  assert.deepEqual(w.tick(1000, base), { type: "scan", alias: "c".repeat(32) });
  w.onScanStarted(true, 1000, { sf: 9 });
  w.onAnswer(rep, 5, 2, -80, 3000);
  assert.equal(w.tick(20000, north(10)), null, "not moved");
  assert.equal(w.tick(15000, north(100)), null, "not 15 s yet");
  assert(w.tick(20000, north(100)));
  w.onScanStarted(true, 20000);
  w.onAnswer(rep, -9, -4, -110, 22000);   // we hear it badly: yellow
  w.tick(40000, north(200)); w.onScanStarted(true, 40000);
  w.onAnswer(rep, 3, null, -90, 42000);   // an answer to somebody else: yellow
  w.tick(60000, north(300)); w.onScanStarted(true, 60000);
  w.tick(69000, north(300));              // nobody answered: red
  w.tick(80000, north(400)); w.onScanStarted(false, 80000);
  w.tick(90000, north(400));              // refused: no dot, asked again
  w.onScanStarted(true, 90000); w.onAnswer(rep, 4, 4, -90, 91000);
  assert.deepEqual(w.dots.map(d => d.q), ["green", "yellow", "yellow", "red", "green"]);
  const s = R.sigWalkSummary(w.dots, null);
  assert.deepEqual([s.green, s.yellow, s.red], [2, 2, 1]);
  near(s.far, 400);
  near(R.sigWalkSummary(w.dots, north(-100)).far, 500);
  const csv = R.sigWalkCsv(rep, w.dots).trim().split("\n");
  assert.equal(csv.length, 6);
  assert.equal(csv[0], "time_iso,repeater,lat,lon,result,we_hear_it_snr_db,it_hears_us_snr_db,rssi_dbm");
  assert.equal(csv[1], `1970-01-01T00:00:01Z,${rep},56,10,green,5,2,-80`);
});

console.log(`OK  ${count} signal tool tests`);
