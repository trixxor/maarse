// Tests the rules of the Denmark simulator's war driving layer: the hexagons, the colours, the answers of the server
// and the reading of one's own points.
//   node tools/war_driving_map_test.mjs
import { readFileSync } from "node:fs";
import assert from "node:assert";

const read = (path) => readFileSync(new URL("../" + path, import.meta.url), "utf8");
const source = read("docs/denmark/wardriving.js");
const m = source.match(/\/\/ <war-driving-map>([\s\S]*?)\/\/ <\/war-driving-map>/);
if (!m) throw new Error("could not find the <war-driving-map> block in wardriving.js");
const W = new Function(m[1] + "\nreturn pure;")();

let checks = 0;
const test = async (name, fn) => { await fn(); checks++; console.log("OK  " + name); };

await test("the radius follows the zoom, and is one the server knows", () => {
  assert.deepEqual([5, 7, 8, 9, 11, 12, 16].map(W.radiusFor), [5000, 5000, 5000, 1000, 1000, 250, 250]);
});

await test("colours: strong from 0 dB, medium from -10, weak, grey for silent only", () => {
  assert.deepEqual([3, 0, -1, -10, -11, -32, null, undefined].map(W.quality), ["strong", "strong", "medium", "medium", "weak", "weak", "silent", "silent"]);
});

await test("the grid is the one of maarse-host (hex.rs, matches_the_phone)", () => {
  const c = W.cellOf(56.9, 9.5, 250), mid = W.centreOf(c, 250);
  assert.deepEqual(c, { band: 56, q: -7041, r: 16777 });
  assert(Math.abs(mid.lat - 56.89947544541919) < 1e-9 && Math.abs(mid.lon - 9.496568716298677) < 1e-9);
});

await test("the grid is the same as the web client's", () => {
  const html = read("maarse-client/index.html").match(/\/\/ <war-driving>([\s\S]*?)\/\/ <\/war-driving>/)[1];
  const client = new Function(html + "\nreturn wdCell;")();
  for (let i = 0; i < 2000; i++) {
    const lat = 54.4 + (i * 0.0017973) % 3.6, lon = 7.5 + (i * 0.0043111) % 8;
    for (const radius of [250, 1000, 5000]) assert.deepEqual(W.cellOf(lat, lon, radius), client(lat, lon, radius), `${lat} ${lon} ${radius}`);
  }
});

await test("a hexagon is drawn round the server's rounded centre, also next to a whole degree", () => {
  let edge = 0;
  for (const radius of [250, 1000, 5000]) {
    const places = [];
    for (let i = 0; i < 400; i++) places.push([54.5 + (i * 0.00877) % 3, 8 + (i * 0.0171) % 6]);
    for (let i = 0; i < 200; i++) places.push([i % 2 ? 55.9999 - i * 0.000001 : 56.0001 + i * 0.000001, 9 + i * 0.013]);
    for (const [lat, lon] of places) {
      const cell = W.cellOf(lat, lon, radius), mid = W.centreOf(cell, radius);
      if (Math.floor(mid.lat) !== cell.band) edge++;
      const sent = { lat: +mid.lat.toFixed(4), lon: +mid.lon.toFixed(4) };
      const got = W.corners(sent.lat, sent.lon, radius);
      assert.equal(got.length, 6);
      // The corners are one radius from the cell's own centre. Two grids can have centres that round to the same four
      // decimals, a few metres apart: that rounding is the limit.
      const scale = 111320 * Math.cos((cell.band + 0.5) * Math.PI / 180);
      for (const [a, b] of got) {
        const d = Math.hypot((a - mid.lat) * 110570, (b - mid.lon) * scale);
        assert(Math.abs(d - radius) < 12, `${lat} ${lon} ${radius}: corner ${d} m, band ${cell.band}`);
      }
    }
  }
  assert(edge > 0, "the test must include centres that lie in the neighbouring degree");
});

await test("a click is inside the hexagon it was made in", () => {
  const c = W.cellOf(56.2, 10.2, 1000), mid = W.centreOf(c, 1000), ring = W.corners(+mid.lat.toFixed(4), +mid.lon.toFixed(4), 1000);
  assert(W.inside(mid.lat, mid.lon, ring));
  assert(W.inside(mid.lat + 900 / 110570, mid.lon, ring), "near the top corner");
  assert(!W.inside(mid.lat + 1100 / 110570, mid.lon, ring));
  assert(!W.inside(mid.lat, mid.lon + 950 / 61900, ring), "beyond a side");
});

const cell = (over) => ({ lat: 56.1235, lon: 10.1234, snr: -4, points: 3, silent: 1, nodes: ["aa"], equipment: [{ antenna: "builtin", placement: "inside", points: 3 }], last: "2026-11-18", ...over });

await test("answers that do not have the right shape are refused or cleaned", () => {
  assert.throws(() => W.parseCells({ error: "x" }));
  assert.throws(() => W.parseCells(null));
  assert.equal(W.parseCells({ cells: [cell(), null, cell({ lat: "56" }), cell({ lon: 500 })] }).length, 1);
  const [c] = W.parseCells({ cells: [cell({ snr: "<b>", points: "<img>", nodes: null, equipment: "x" })] });
  assert.deepEqual([c.snr, c.points, c.nodes, c.equipment], [null, 0, [], []]);
});

await test("the same cell from two servers is shown once", () => {
  const a = W.parseCells({ cells: [cell({ snr: null, points: 2, silent: 2, nodes: [], equipment: [{ antenna: "stick", placement: "roof", points: 2 }] }), cell({ lat: 55 })] });
  const b = W.parseCells({ cells: [cell({ last: "2026-11-20", nodes: ["aa", "bb"] })] });
  const c = W.parseCells({ cells: [cell({ snr: -9, nodes: ["bb"] })] });
  const all = W.mergeCells([a, b, c]);
  assert.equal(all.length, 2);
  const m = all.find((x) => x.lat === 56.1235);
  assert.deepEqual([m.snr, m.points, m.silent, m.last], [-4, 8, 4, "2026-11-20"]);
  assert.deepEqual(m.nodes.sort(), ["aa", "bb"]);
  assert.deepEqual(m.equipment.map((e) => [e.antenna, e.points]).sort(), [["builtin", 6], ["stick", 2]]);
  assert.equal(b[0].points, 3, "the input is not changed");
});

const point = (id, got) => ({ id, got, lat: 56, lon: 10, snr: 1, equipment: { antenna: "stick", placement: "roof" } });

await test("own points are read page by page, from next to next, without doubles", async () => {
  const pages = { 0: { points: [point("a", 5), point("b", 7)], next: 7, more: true }, 7: { points: [point("b", 7), point("c", 9)], next: 10, more: false } };
  const asked = [], into = new Map();
  const since = await W.readPages(async (s) => { asked.push(s); return pages[s]; }, 0, into);
  assert.deepEqual([asked, since, [...into.keys()]], [[0, 7], 10, ["a", "b", "c"]]);
});

await test("a server that never moves on is not asked for ever", async () => {
  let n = 0;
  assert.equal(await W.readPages(async () => { n++; return { points: [point("a", 1)], next: 3, more: true }; }, 3, new Map()), 3);
  assert.equal(n, 1);
  n = 0;
  await W.readPages(async (s) => { n++; return { points: [], next: s + 1, more: true }; }, 0, new Map());
  assert.equal(n, 100);
  assert.equal(await W.readPages(async () => ({ points: [], more: false }), 42, new Map()), 42, "without next, ask from the same time again");
  await assert.rejects(W.readPages(async () => ({ cells: [] }), 0, new Map()));
});

await test("the filters", () => {
  assert(W.matches(point("a"), "", "") && W.matches(point("a"), "roof", "stick"));
  assert(!W.matches(point("a"), "inside", "") && !W.matches(point("a"), "", "builtin") && !W.matches({ id: "x" }, "roof", ""));
});

await test("the key goes only over https, or to this computer or a private network", () => {
  for (const ok of ["https://nj01.dk.eu.maarse.dk", "http://127.0.0.1:8080", "http://localhost:1", "http://192.168.1.2"]) assert(W.mayHaveKey(ok), ok);
  for (const no of ["http://example.org", "https://user:pw@example.org", "nj01.dk.eu.maarse.dk", "javascript:alert(1)", "", "http://10.example.org"]) assert(!W.mayHaveKey(no), no);
});

await test("the area is given as minlon,minlat,maxlon,maxlat within the world", () => {
  assert.equal(W.bboxOf(54, 7, 58, 15.5), "7.00000,54.00000,15.50000,58.00000");
  assert.equal(W.bboxOf(-100, -200, 100, 200), "-180.00000,-90.00000,180.00000,90.00000");
});

console.log(`\n${checks} war driving map checks passed`);
