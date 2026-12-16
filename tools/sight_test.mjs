// Tests the rules of Sight in the web client (the <sight> block): directions, and where bearings cross. The same
// cases as SightRulesTest.kt in the Android app.
//   node tools/sight_test.mjs
import { readFileSync } from "fs";
import { fileURLToPath } from "url";
import path from "path";
import assert from "assert";

const here = path.dirname(fileURLToPath(import.meta.url));
const html = readFileSync(path.join(here, "..", "maarse-client", "index.html"), "utf8");
const a = html.indexOf("// <sight>"), b = html.indexOf("// </sight>");
assert(a > 0 && b > a, "the sight block was not found in index.html");
const R = new Function(html.slice(a, b) +
  "return { sightBearing, sightShort, sightWord, sightRadius, sightDirection, sightPlace, sightAlong, sightCross };")();

const me = { lat: 56, lon: 10 };
const at = (east, north) => ({ lat: 56 + north / 111195, lon: 10 + east / (111195 * Math.cos(56 * Math.PI / 180)) });
const near = (got, want, by = 1) => assert(Math.abs(got - want) <= by, `${got} is not about ${want}`);
const metres = (p, q) => Math.hypot((p.lat - q.lat) * 111195, (p.lon - q.lon) * 111195 * Math.cos(p.lat * Math.PI / 180));
const bearing = (east, north, deg, half = 45) => ({ from: at(east, north), deg, half });
let count = 0;
const test = (name, fn) => { fn(); count++; console.log("ok   " + name); };

test("bearings and words", () => {
  near(R.sightBearing(me, at(0, 1000)), 0);
  near(R.sightBearing(me, at(1000, 0)), 90);
  near(R.sightBearing(me, at(-1000, -1000)), 225);
  assert.equal(R.sightShort(350), "N");
  assert.equal(R.sightShort(44), "NE");
  assert.equal(R.sightWord(228), "south-west");
});

test("typed directions and places", () => {
  assert.equal(R.sightDirection("135"), 135);
  assert.equal(R.sightDirection(" se "), 135);
  assert.equal(R.sightDirection("south-east"), 135);
  assert.equal(R.sightDirection("360°"), 0);
  assert.equal(R.sightDirection(""), null);
  assert.equal(R.sightDirection("361"), null);
  assert.deepEqual(R.sightPlace("56.5, 10.25"), { lat: 56.5, lon: 10.25 });
  assert.equal(R.sightPlace("here"), null);
  assert.equal(R.sightPlace("95, 10"), null);
});

test("position precision", () => {
  assert.deepEqual([1, 2, 3, undefined].map(R.sightRadius), [10000, 1000, 0, 0]);
});

test("two bearings cross", () => {
  const c = R.sightCross([bearing(0, 0, 0), bearing(-2000, 2000, 90)]);
  assert.equal(c.status, "found");
  near(metres(c.at, at(0, 2000)), 0, 20);
  near(c.radiusM, 1414, 60);
  const three = R.sightCross([bearing(0, 0, 0), bearing(-2000, 2000, 90), bearing(-2000, 0, 45)]);
  assert(three.radiusM < c.radiusM);
});

test("bearings that do not cross", () => {
  assert.equal(R.sightCross([bearing(0, 0, 0)]).status, "need-two");
  assert.equal(R.sightCross([bearing(0, 0, 0), bearing(10, 0, 90)]).status, "same-spot");
  assert.equal(R.sightCross([bearing(0, 0, 0), bearing(1000, 0, 5)]).status, "parallel");
  assert.equal(R.sightCross([bearing(0, 0, 180), bearing(-2000, 2000, 90)]).status, "no-meet");
});

console.log(count + " tests passed");
