// Tests the rules of "Are you OK?" and "A message's journey" in the web client (the <trip-tools> block): when the
// warning and the alarm come, what is sent again, what the messages say and how a trace becomes a way. The same
// cases as TripToolsTest.kt in the Android app.
//   node tools/trip_tools_test.mjs
import { readFileSync } from "fs";
import { fileURLToPath } from "url";
import path from "path";
import assert from "assert";

const here = path.dirname(fileURLToPath(import.meta.url));
const html = readFileSync(path.join(here, "..", "maarse-client", "index.html"), "utf8");
const a = html.indexOf("// <trip-tools>"), b = html.indexOf("// </trip-tools>");
assert(a > 0 && b > a, "the trip tools block was not found in index.html");
const R = new Function(html.slice(a, b) +
  "return { CI, ciStart, ciPhase, ciTick, ciSent, ciAnswer, ciInterval, ciStartText, ciEndText, ciClearText, ciAlarmText, JN, jnBuild, jnWorst, jnLines };")();

const min = 60000, peter = "3".repeat(32);
let count = 0;
const test = (name, fn) => { fn(); count++; console.log("ok   " + name); };
const fill = (k, ...v) => k.replace(/\{(\d+)\}/g, (_, i) => v[+i]);

test("the warning comes first, then the alarm", () => {
  let [t, act] = R.ciTick(R.ciStart(peter, 30, 0), 29 * min);
  assert.equal(act, "");
  [t, act] = R.ciTick(t, 30 * min);
  assert.equal(act, "warn");
  assert.equal(R.ciPhase(t), "warn");
  assert.equal(R.ciTick(t, 35 * min - 1)[1], "");
  [t, act] = R.ciTick(t, 35 * min);
  assert.equal(act, "alarm");
  assert.equal(R.ciPhase(t), "alarm");
});

test("noticed hours late it still warns first", () => {
  assert.equal(R.ciTick(R.ciStart(peter, 15, 0), 600 * min)[1], "warn");
});

test("answering starts the clock again", () => {
  const t = R.ciAnswer(R.ciTick(R.ciStart(peter, 60, 0), 60 * min)[0], 62 * min);
  assert.equal(R.ciPhase(t), "run");
  assert.equal(t.due, 122 * min);
});

test("an unconfirmed alarm is sent three times, a held or arrived one not again", () => {
  let t = R.ciTick(R.ciStart(peter, 15, 0), 15 * min)[0], sends = 0, act;
  for (let now = 20 * min; now < 60 * min; now += min) {
    [t, act] = R.ciTick(t, now);
    if (act === "alarm") { t = R.ciSent(t, now); sends++; }
  }
  assert.equal(sends, R.CI.MAX_SENDS);
  const one = { ...t, sends: 1, lastSendAt: 20 * min, delivered: false };
  assert.equal(R.ciTick(one, 40 * min, true)[1], "");
  assert.equal(R.ciTick({ ...one, delivered: true }, 40 * min)[1], "");
  assert.equal(R.ciTick(one, 40 * min)[1], "alarm");
  // Not sent for want of a connection: tried again at once.
  assert.equal(R.ciTick({ ...one, sends: 0 }, 20 * min + 1)[1], "alarm");
});

const now = 3 * 24 * 3600000;
const alarm = pos => R.ciAlarmText(R.ciStart(peter, 30, 0, pos ? { lat: -56.123456, lon: -101.234567, at: 0 } : null), now, fill);

test("the alarm has position and time", () => {
  assert(alarm(true).startsWith("ALARM:"));
  assert(alarm(true).includes("-56.12346, -101.23457"));
  assert(alarm(false).includes("position is not known"));
  assert.equal(R.ciInterval(30, fill), "30 min");
  assert.equal(R.ciInterval(240, fill), "4 h");
});

test("every message fits one radio message, in English and in Danish", () => {
  const da = JSON.parse(readFileSync(path.join(here, "..", "i18n", "da.json"), "utf8")).texts;
  const tx = dict => (k, ...v) => { assert(dict === null || dict[k], "no Danish text for: " + k); return fill(dict ? dict[k] : k, ...v); };
  for (const dict of [null, da]) {
    const x = tx(dict);
    const trip = R.ciStart(peter, 30, 0, { lat: -56.123456, lon: -101.234567, at: 0 });
    for (const text of [R.ciStartText(240, x), R.ciStartText(30, x), R.ciEndText(x), R.ciClearText(x), R.ciAlarmText(trip, now, x),
        R.ciAlarmText({ ...trip, pos: null }, now, x), x("Test message from Må:rse. You do not need to answer.")])
      assert(Buffer.byteLength(text) <= 148, `${Buffer.byteLength(text)} bytes: ${text}`);
  }
});

const nodes = [
  { addr: "00aa" + "1".repeat(28), name: "Hill", geo: { lat: 56.1, lon: 10.1 } },
  { addr: "00bb" + "2".repeat(28), name: "Server", geo: null },
  { addr: "00cc" + "3".repeat(28), name: "One of two", geo: null },
  { addr: "00cc" + "4".repeat(28), name: "Two of two", geo: null },
];
const me = { id: "", addr: "a".repeat(32), name: null, geo: { lat: 56, lon: 10 } };
const to = { id: "3333", addr: peter, name: "Peter", geo: { lat: 56.3, lon: 10.3 } };

test("the signal of each leg both ways, the internet leg apart", () => {
  const way = R.jnBuild(me, to, [0x00aa, 0x00bb], [7, -3, 10], [10, 2, 8], nodes, false);
  assert.deepEqual(way.stops.slice(1).map(s => s.name), ["Hill", "Server", "Peter"]);
  assert.deepEqual(way.legs[0], { out: 7, back: 8, internet: false });
  assert.deepEqual(way.legs[1], { out: -3, back: 2, internet: false });
  assert.deepEqual(way.legs[2], { out: 10, back: 10, internet: true });
  assert.equal(R.jnWorst(way.legs[1]), -3);
});

test("a radio of our own has no internet leg", () => {
  assert.equal(R.jnBuild(me, to, [], [10], [10], nodes, true).legs[0].internet, false);
  assert.equal(R.jnBuild(me, to, [], [10], [10], nodes, false).legs[0].internet, true);
});

test("unknown stops and missing values are said", () => {
  const way = R.jnBuild(me, to, [0x00cc, 0x0abc], [1], [1, 2, 3], nodes, false);
  assert.equal(way.stops[1].name, null);
  assert.equal(way.stops[2].id, "0abc");
  assert.equal(way.legs[0].out, null);
  assert.equal(way.legs[0].back, 3);
  const lines = R.jnLines(way);
  assert.equal(lines.length, 1);
  assert.equal(lines[0].kind, "unknown");
});

test("lines keep internet apart", () => {
  assert.deepEqual(R.jnLines(R.jnBuild(me, to, [0x00aa], [2, 10], [10, 3], nodes, false)).map(l => l.kind), ["radio", "internet"]);
});

console.log(`${count} tests OK`);
