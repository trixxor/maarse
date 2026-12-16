// Tests the web client's war driving rules (measuring, thinning, the point, upload and delete) with a fake radio list
// and a fake server. The grid is checked against the places that maarse-host and the Android app must also agree on.
//   node tools/war_driving_test.mjs
import { readFileSync } from "node:fs";
import assert from "node:assert";

const html = readFileSync(new URL("../maarse-client/index.html", import.meta.url), "utf8");
const m = html.match(/\/\/ <war-driving>([\s\S]*?)\/\/ <\/war-driving>/);
if (!m) throw new Error("could not find the <war-driving> block in index.html");
const W = new Function(m[1] + `
return { WD, wdNewId, wdMetres, wdCell, wdKeep, wdFixed, wdFixedNeighbours, wdRecord, wdPosition, wdScanDue, wdKeepFor, wdSilence, covCells, covSharedRadius, covSharedArea, covSharedCells, wdCounts,
  wdEquipment, wdPoint, wdServer, wdNickOk, wdBatch, wdSync, wdDelete, wdCells, wdCellCentre, wdQuality,
  wdFoundRecord, wdFoundSorted, wdFoundSummary, wdKm, wdDb };`)();

let checks = 0;
const test = async (name, fn) => { await fn(); checks++; console.log("OK  " + name); };
const hex = (c, n = 32) => c.repeat(n).slice(0, n);
// The same ground distances as the grid: 110,570 m per degree of latitude.
const north = (p, metres) => ({ lat: p.lat + metres / 111195, lon: p.lon });

// The centre of a cell, as maarse-host/src/wardriving/hex.rs computes it.
const centre = (c, radius) => {
  const x = radius * Math.sqrt(3) * (c.q + c.r / 2), y = radius * 1.5 * c.r;
  return { lat: y / 110570, lon: x / (111320 * Math.cos((c.band + 0.5) * Math.PI / 180)) };
};

await test("a cell's centre lies in its own cell, at every radius", () => {
  for (const lat of [54.5, 55.25, 55.7, 56.4, 56.9, 57.6])
    for (const lon of [7.6, 8.0, 9.5, 10.123456, 12.6, 15.4])
      for (const radius of [250, 577.35, 1000, 5000]) {
        const c = W.wdCell(lat, lon, radius), mid = centre(c, radius);
        assert.deepEqual(W.wdCell(mid.lat, mid.lon, radius), c, `${lat} ${lon} ${radius}`);
        assert(W.wdMetres({ lat, lon }, mid) < radius * 1.02, "the place is within one corner radius of the centre");
      }
});

await test("the same cell and centre as maarse-host (hex.rs, matches_the_phone)", () => {
  const c = W.wdCell(56.9, 9.5, 250), mid = centre(c, 250);
  assert.deepEqual(c, { band: 56, q: -7041, r: 16777 });
  assert(Math.abs(mid.lat - 56.89947544541919) < 1e-9 && Math.abs(mid.lon - 9.496568716298677) < 1e-9, JSON.stringify(mid));
});

await test("each degree of latitude has its own grid, and no cell number is minus zero", () => {
  assert.equal(W.wdCell(55.9999, 10, 1000).band, 55);
  assert.equal(W.wdCell(56.0, 10, 1000).band, 56);
  const c = W.wdCell(0.0001, -0.0001, 1000);
  assert(Object.is(c.q, 0) && Object.is(c.r, 0), JSON.stringify(c));
});

await test("thinning: at least 100 m apart, at most 10 per field, the first ones stay", () => {
  const fields = new Map(), mid = centre(W.wdCell(56.2, 10.2, W.WD.FIELD_M), W.WD.FIELD_M);
  assert(W.wdKeep(fields, mid.lat, mid.lon));
  assert(!W.wdKeep(fields, mid.lat, mid.lon), "the same place");
  const near = north(mid, 99);
  assert(!W.wdKeep(fields, near.lat, near.lon), "99 m is too close");
  const ok = north(mid, 102);
  assert(W.wdKeep(fields, ok.lat, ok.lon), "102 m is far enough");
  // Many places in one field: never more than 10 are kept.
  const key = JSON.stringify(W.wdCell(mid.lat, mid.lon, W.WD.FIELD_M));
  let kept = 2;
  for (let dy = -500; dy <= 500; dy += 105) for (let dx = -500; dx <= 500; dx += 105) {
    const p = { lat: mid.lat + dy / 111195, lon: mid.lon + dx / (111195 * Math.cos(mid.lat * Math.PI / 180)) };
    if (JSON.stringify(W.wdCell(p.lat, p.lon, W.WD.FIELD_M)) === key && W.wdKeep(fields, p.lat, p.lon)) kept++;
  }
  assert.equal(kept, 10);
  assert.equal([...fields.values()].length, 1);
  // The next field starts empty.
  const next = north(mid, 1100);
  assert(W.wdKeep(fields, next.lat, next.lon));
});

const nodes = new Map([
  [hex("a1"), { role: 1 }], [hex("a3"), { role: 3 }], [hex("a2"), { role: 2 }], [hex("a0"), { role: 0 }],
  [hex("b1"), { role: 1, person: true }], [hex("b2"), {}], ["c1c1c1c1" + hex("1", 24), { role: 1 }], ["c1c1c1c1" + hex("2", 24), { role: 1 }],
  [hex("d1"), { role: 1 }],
]);
const heard = (prefix, over = {}) => ({ prefix, snr: 0, rssi: -90, age: 1, count: 1, ...over });

await test("only repeaters and anchors that are not a person count", () => {
  const list = ["a1", "a3", "a2", "a0", "b1", "b2", "c1", "ee"].map(p => heard(hex(p, 8))).concat(heard("00000000"));
  assert.deepEqual(W.wdFixedNeighbours(list, nodes).map(n => n.addr), [hex("a1"), hex("a3")]);
  // A prefix that another known address (a contact of unknown role) also starts with says nothing.
  assert.deepEqual(W.wdFixedNeighbours([heard("d1d1d1d1")], nodes, ["d1d1d1d1" + hex("9", 24)]), []);
  assert.equal(W.wdFixedNeighbours([heard("d1d1d1d1")], nodes, [hex("d1")]).length, 1);
});

await test("a measurement: fresh, once per packet, RSSI not 0, the strongest", () => {
  const seen = new Map();
  const list = [heard("aaaaaaaa", { snr: 3 }), heard("bbbbbbbb", { snr: 9, age: 16 }), heard("cccccccc", { snr: 12, rssi: 0 }),
    heard("dddddddd", { snr: -4, age: 15 })];
  assert.equal(W.wdRecord(list, seen).prefix, "aaaaaaaa");
  assert.equal(W.wdRecord(list, seen), null, "the same packets again");
  assert.equal(W.wdRecord([heard("dddddddd", { snr: -4, count: 2 })], seen).prefix, "dddddddd");
  assert.equal(W.wdRecord([heard("dddddddd", { snr: -4, count: 2, age: 3 })], seen), null);
});

await test("the position: radio GPS first, otherwise the device if allowed, never older than 10 s", () => {
  const now = 1_000_000, radio = { lat: 56, lon: 10, at: now - 10000 }, device = { lat: 57, lon: 11, acc: 8, at: now - 2000 };
  assert.deepEqual(W.wdPosition(radio, device, true, now), { lat: 56, lon: 10, from: "radio", acc: null });
  assert.deepEqual(W.wdPosition({ ...radio, at: now - 10001 }, device, true, now), { lat: 57, lon: 11, from: "device", acc: 8 });
  assert.equal(W.wdPosition(null, device, false, now), null);
  assert.equal(W.wdPosition(null, { ...device, at: now - 10001 }, true, now), null);
  assert.equal(W.wdPosition({ lat: 0, lon: 0, at: now }, null, true, now), null);
  assert.equal(W.wdPosition(null, { ...device, acc: undefined }, true, now).acc, null);
});

await test("scan: after 200 m, at most every 10 s", () => {
  const here = { lat: 56, lon: 10 }, last = { ...here, at: 100000 };
  assert(W.wdScanDue(null, here, 0), "the first");
  assert(!W.wdScanDue(last, north(here, 150), 160000), "not far enough");
  assert(!W.wdScanDue(last, north(here, 900), 110399), "too soon, however far");
  assert(W.wdScanDue(last, north(here, 205), 110400));
  assert(!W.wdScanDue(last, here, 3700000), "standing still");
});

await test("coverage layers: measured data only, grey where nothing answered", () => {
  const day = 86400000, here = { lat: 56.15, lon: 10.2 }, far = { lat: 56.25, lon: 10.2 };
  const all = [{ t: 39 * day + 1, ...here, node: "aa", snr: -5, snrUp: null }, { t: 0, ...far, node: null, snr: null, snrUp: null }];
  const fills = layer => W.covCells(all, layer, W.WD.FIELD_M, 40 * day).map(c => c.fill).sort();
  assert.deepEqual(fills("best"), ["medium", "none"]);
  assert.deepEqual(fills("repeater"), ["node", "none"]);
  assert.deepEqual(fills("up"), ["none"]);
  assert.deepEqual(fills("dead"), ["none"]);
  assert.deepEqual(fills("age"), ["old", "today"]);
});

await test("silence is published only after two scans in a row without an answer", () => {
  const s = W.wdSilence();
  assert.deepEqual(s.missed("a"), []);
  assert.deepEqual(s.missed("b"), ["a", "b"]);
  s.answered();
  assert.deepEqual(s.missed("c"), []);
});

await test("the shared map takes the server's fields as they are (as in the app)", () => {
  assert.deepEqual([400, 800, 1600, 6400].map(W.covSharedRadius), [250, 250, 5000, 5000]);
  assert.equal(W.covSharedArea({ west: 9.86, south: 57.27, east: 9.93, north: 57.31 }, 250), "9.8,57.2,10,57.4");
  assert.equal(W.covSharedArea({ west: 9.86, south: 57.27, east: 9.93, north: 57.31 }, 5000), "9,57,10,58");
  const cells = [{ lat: 57.29, lon: 9.89, snr: -4, nodes: ["aa", "bb"], heard: [{ node: "aa", snr: -9 }, { node: "bb", snr: -4 }], last: "2026-12-13" },
    { lat: 57.3, lon: 9.9, snr: null, last: "2026-10-01" }, { lat: "x", lon: 1 }, null];
  const now = Date.parse("2026-12-15"), of = layer => W.covSharedCells(cells, layer, now).map(c => c.fill);
  assert.deepEqual(of("best"), ["medium", "none"]);
  assert.deepEqual(of("repeater"), ["node", "none"]);
  assert.equal(W.covSharedCells(cells, "repeater", now)[0].node, "bb");
  assert.deepEqual(of("dead"), ["none"]);
  assert.deepEqual(of("up"), []);
  assert.deepEqual(of("age"), ["week", "old"]);
  assert.deepEqual(W.covSharedCells(undefined, "best", now), []);
});

await test("our own repeaters and moving ones do not count", () => {
  assert(W.wdCounts("aa", false, new Set(["bb"])));
  assert(!W.wdCounts("bb", false, new Set(["bb"])));
  assert(!W.wdCounts("aa", true, new Set()));
});

await test("thinning is kept apart for each node and for silence", () => {
  const trip = new Map();
  assert(W.wdKeepFor(trip, "a", 56.1, 10.2));
  assert(!W.wdKeepFor(trip, "a", 56.1, 10.2), "the same place");
  assert(W.wdKeepFor(trip, "b", 56.1, 10.2), "another node heard there");
  assert(W.wdKeepFor(trip, null, 56.1, 10.2), "silence there");
  assert(!W.wdKeepFor(trip, null, 56.1, 10.2));
});

await test("equipment: antenna and place are needed, gain is -10 to 30 or empty, note at most 60", () => {
  const form = { antenna: "stick", placement: "roof", gain: " 3,5 ", note: "x".repeat(80) };
  const r = W.wdEquipment(form).equipment;
  assert.equal(r.gain_dbi, 3.5);
  assert.equal(r.note.length, 60);
  assert.equal(W.wdEquipment({ ...form, gain: "" }).equipment.gain_dbi, null);
  assert.equal(W.wdEquipment({ ...form, gain: "-10" }).equipment.gain_dbi, -10);
  for (const gain of ["31", "-10.1", "abc", "1e1", "0x3", "NaN"]) assert(W.wdEquipment({ ...form, gain }).error, gain);
  assert(W.wdEquipment({ ...form, antenna: "" }).error);
  assert(W.wdEquipment({ ...form, placement: "boat" }).error);
  // Characters, not UTF-16 units.
  assert.equal(Array.from(W.wdEquipment({ ...form, note: "\u{1F600}".repeat(70) }).equipment.note).length, 60);
});

const equipment = { antenna: "stick", gain_dbi: null, placement: "inside", note: "" };
const radio = { freq: 869618000, bw: 62500, sf: 8, cr: 5, power: 22 };
const point = (n, trip = hex("1"), over = {}) => W.wdPoint({ id: n.toString(16).padStart(32, "0"), trip, t: 1000 + n,
  at: { lat: 56.1, lon: 10.1, from: "radio", acc: null }, node: hex("a1"), snr: -4, rssi: -97, radio, equipment, board: 3, ...over });

await test("a point has exactly the fields of the API; nothing is made up", () => {
  assert.deepEqual(point(1), {
    id: "1".padStart(32, "0"), trip: hex("1"), t: 1001, lat: 56.1, lon: 10.1, pos: "radio", acc_m: null, kind: "heard", node: hex("a1"), snr: -4, rssi: -97,
    radio: { freq_khz: 869618, bw_hz: 62500, sf: 8, cr: 5, tx_dbm: 22 },
    equipment: { board: 3, antenna: "stick", gain_dbi: null, placement: "inside", note: "" }, app: "web",
  });
  assert.equal(point(1, hex("1"), { board: null }).equipment.board, null);
  for (const missing of ["radio", "equipment", "at"]) assert.equal(point(1, hex("1"), { [missing]: null }), null, missing);
  assert.equal(point(1, hex("1"), { node: "abcd" }), null);
  const silent = point(2, hex("1"), { node: null, snr: undefined, rssi: undefined });
  assert.deepEqual([silent.kind, silent.node, silent.snr, silent.rssi, "snr_up" in silent], ["silent", null, null, null, false]);
  assert.equal(point(3, hex("1"), { snrUp: -9 }).snr_up, -9);
  assert.equal(point(5, hex("1"), { rssi: 0 }).rssi, null, "a phone node's radio gives no dBm");
  assert(!("snr_up" in point(4, hex("1"), { snrUp: null })));
  const a = W.wdNewId(), b = W.wdNewId();
  assert(/^[0-9a-f]{32}$/.test(a) && a !== b);
});

await test("the warning is the Android app's, word for word", () => {
  const kt = readFileSync(new URL("../android/app/src/main/java/dk/maarse/app/WarDrive.kt", import.meta.url), "utf8");
  const start = kt.indexOf("const val WARNING ="), end = kt.indexOf("/**", start);
  const text = [...kt.slice(start, end).matchAll(/"([^"]*)"/g)].map(x => x[1]).join("");
  assert.equal(W.WD.WARNING, text);
  assert.equal(W.WD.DELAY, "Others see it one hour after it is uploaded.");
});

await test("the server address", () => {
  assert.equal(W.wdServer(""), "https://nj01.dk.eu.maarse.dk");
  assert.equal(W.wdServer(" example.org/ "), "https://example.org");
  assert.equal(W.wdServer("https://example.org/maarse//"), "https://example.org/maarse");
  assert.equal(W.wdServer("http://127.0.0.1:8080"), "http://127.0.0.1:8080");
  assert.equal(W.wdServer("http://192.168.1.4:8080"), "http://192.168.1.4:8080");
  for (const bad of ["http://example.org", "ftp://example.org", "https://a:b@example.org", "https://example.org/?x=1", "https://", "http://10.example.org"])
    assert.equal(W.wdServer(bad), null, bad);
  assert(W.wdNickOk("Driver 1") && W.wdNickOk("Søren_K.") && !W.wdNickOk("ab") && !W.wdNickOk(" abc") && !W.wdNickOk("a<b>c") && !W.wdNickOk("x".repeat(21)));
});

await test("a batch is at most 200 points and 128 KB", () => {
  const many = Array.from({ length: 450 }, (_, i) => point(i));
  assert.equal(W.wdBatch(many).length, 200);
  const long = many.map(p => ({ ...p, equipment: { ...p.equipment, note: "é".repeat(600) } }));
  const batch = W.wdBatch(long), size = n => new TextEncoder().encode(JSON.stringify({ points: long.slice(0, n) })).length;
  assert(batch.length < 200 && size(batch.length) <= 131072 && size(batch.length + 1) > 131072, "" + batch.length);
  assert.equal(W.wdBatch(many, 7).length, 7);
});

// A queue in memory and a server that answers as docs/reference/war-driving-api.md says.
const memory = (points = []) => {
  const m = new Map(points.map(p => [p.id, p]));
  return { m, all: async () => [...m.values()], remove: async ids => { for (const id of ids) m.delete(id); } };
};
const server = (answer = {}) => {
  const calls = [];
  const fetcher = async (url, o) => {
    const path = url.replace(/^https:\/\/s\.example\/api\/public\/wardriving\//, ""), body = o.body ? JSON.parse(o.body) : undefined;
    calls.push({ method: o.method, path, key: o.headers.Authorization, body, redirect: o.redirect, credentials: o.credentials });
    const own = answer[o.method + " " + path.split("?")[0]];
    const r = own ? own(body, calls) : path === "contributor" ? (o.method === "POST" ? [200, { id: hex("c"), key: hex("f", 64) }] : [200, {}])
      : path === "points" ? [200, { accepted: body.points.map(p => p.id), refused: [] }] : [200, { deleted: 3 }];
    if (r === "offline") throw new TypeError("Failed to fetch");
    return { status: r[0], json: async () => { if (r[1] === undefined) throw new SyntaxError("not JSON"); return r[1]; } };
  };
  return { calls, fetcher };
};
const run = async (s, queue, account = null, nick = "") => {
  const out = { account, refused: [], sent: 0 };
  out.result = await W.wdSync({ fetcher: s.fetcher, server: "https://s.example", queue, account, nick,
    saveAccount: a => { out.account = a; }, refused: r => out.refused.push(...r), sent: n => out.sent += n });
  return out;
};

await test("nothing waiting and no key: no request at all", async () => {
  const s = server();
  assert.equal((await run(s, memory())).result.state, "idle");
  assert.equal(s.calls.length, 0);
});

await test("the first upload registers, then sends batches of at most 200", async () => {
  const s = server(), q = memory(Array.from({ length: 450 }, (_, i) => point(i)));
  const r = await run(s, q, null, "Driver");
  assert.equal(r.result.state, "done");
  assert.equal(q.m.size, 0);
  assert.equal(r.sent, 450);
  assert.deepEqual(r.account, { id: hex("c"), key: hex("f", 64), nick: "Driver" });
  assert.deepEqual(s.calls.map(c => [c.method, c.path, c.body?.points?.length]), [["POST", "contributor", undefined], ["POST", "points", 200], ["POST", "points", 200], ["POST", "points", 50]]);
  assert.deepEqual(s.calls[0].body, { nickname: "Driver" });
  assert.equal(s.calls[0].key, undefined);
  assert(s.calls.slice(1).every(c => c.key === "Bearer " + hex("f", 64) && c.redirect === "error" && c.credentials === "omit"));
});

await test("without a nickname the contributor is anonymous", async () => {
  const s = server();
  await run(s, memory([point(1)]));
  assert.deepEqual(s.calls[0].body, { nickname: null });
});

await test("a taken nickname: nothing is uploaded", async () => {
  const s = server({ "POST contributor": () => [409, { error: "nickname taken" }] }), q = memory([point(1)]);
  const r = await run(s, q, null, "Driver");
  assert.equal(r.result.state, "nickTaken");
  assert.equal(q.m.size, 1);
  assert.equal(r.account, null);
  assert.deepEqual(s.calls.map(c => c.path), ["contributor"]);
  // The same when an existing contributor changes to a taken name; emptying it goes through.
  const t = server({ "PATCH contributor": body => body.nickname ? [409, {}] : [200, {}] }), account = { id: hex("c"), key: hex("f", 64), nick: "Old" };
  assert.equal((await run(t, q, account, "Driver")).result.state, "nickTaken");
  assert.equal(q.m.size, 1);
  const empty = await run(t, q, account, "");
  assert.equal(empty.result.state, "done");
  assert.equal(empty.account.nick, null);
  assert.equal(q.m.size, 0);
});

await test("a nickname the rules do not allow is not sent", async () => {
  const s = server();
  assert.equal((await run(s, memory([point(1)]), null, "x")).result.state, "nickBad");
  assert.equal(s.calls.length, 0);
});

await test("a point leaves only when the server lists it as accepted or refused", async () => {
  const s = server({ "POST points": (body, calls) => calls.filter(c => c.path === "points").length > 1 ? [200, { accepted: [], refused: [] }]
    : [200, { accepted: [body.points[0].id, "unknown"], refused: [{ id: body.points[1].id, reason: "outside" }, { id: "", reason: "format" }] }] });
  const q = memory([point(1), point(2), point(3)]);
  const r = await run(s, q);
  assert.deepEqual([...q.m.keys()], [point(3).id]);
  assert.deepEqual(r.refused, ["outside"]);
  assert.equal(r.sent, 1);
  assert.equal(r.result.state, "error", "an answer that settles nothing ends the round");
  assert.equal(s.calls.filter(c => c.path === "points").length, 2);
});

await test("every failure keeps the points and is tried again later", async () => {
  const account = { id: hex("c"), key: hex("f", 64), nick: null };
  for (const [status, state] of [[400, "error"], [401, "badKey"], [403, "blocked"], [404, "off"], [429, "wait"], [500, "error"], [507, "full"]]) {
    const q = memory([point(1)]);
    assert.equal((await run(server({ "POST points": () => [status, { error: "x" }] }), q, account)).result.state, state, "" + status);
    assert.equal(q.m.size, 1);
  }
  const q = memory([point(1)]);
  assert.equal((await run(server({ "POST points": () => "offline" }), q, account)).result.state, "offline");
  assert.equal((await run(server({ "POST points": () => [200] }), q, account)).result.state, "error", "a page that is not JSON");
  assert.equal((await run(server({ "POST points": () => [200, { ok: true }] }), q, account)).result.state, "error");
  assert.equal((await run(server({ "POST contributor": () => [200, {}] }), q)).result.state, "error", "no key in the answer");
  assert.equal(q.m.size, 1);
  assert.equal((await run(server(), q, account)).result.state, "done");
  assert.equal(q.m.size, 0);
});

await test("a batch the server finds too large is split", async () => {
  const s = server({ "POST points": body => body.points.length > 3 ? [413, {}] : [200, { accepted: body.points.map(p => p.id), refused: [] }] });
  const q = memory(Array.from({ length: 10 }, (_, i) => point(i)));
  assert.equal((await run(s, q, { id: hex("c"), key: hex("f", 64), nick: null })).result.state, "done");
  assert.equal(q.m.size, 0);
});

await test("delete one trip, or everything, here and on the server", async () => {
  const account = { id: hex("c"), key: hex("f", 64), nick: null }, other = hex("2");
  const q = memory([point(1), point(2, other), point(3)]);
  const s = server();
  const one = await W.wdDelete({ fetcher: s.fetcher, server: "https://s.example", queue: q, account, trip: other });
  assert.deepEqual([one.state, one.deleted], ["done", 3]);
  assert.equal(q.m.size, 2);
  assert.deepEqual([s.calls[0].method, s.calls[0].path, s.calls[0].key], ["DELETE", "mine?trip=" + other, "Bearer " + account.key]);
  await W.wdDelete({ fetcher: s.fetcher, server: "https://s.example", queue: q, account, trip: null });
  assert.equal(q.m.size, 0);
  assert.equal(s.calls[1].path, "mine");
  // No key: only what waits here. A failure is reported; an unknown key is to be forgotten.
  const t = server();
  assert.equal((await W.wdDelete({ fetcher: t.fetcher, server: "https://s.example", queue: memory([point(1)]), account: null, trip: null })).state, "local");
  assert.equal(t.calls.length, 0);
  assert.equal((await W.wdDelete({ fetcher: server({ "DELETE mine": () => "offline" }).fetcher, server: "https://s.example", queue: memory(), account, trip: null })).state, "offline");
  assert.equal((await W.wdDelete({ fetcher: server({ "DELETE mine": () => [429, {}] }).fetcher, server: "https://s.example", queue: memory(), account, trip: null })).state, "wait");
  const gone = await W.wdDelete({ fetcher: server({ "DELETE mine": () => [401, {}] }).fetcher, server: "https://s.example", queue: memory(), account, trip: null });
  assert.deepEqual([gone.state, gone.forget], ["done", true]);
});

await test("trip cells: the best signal of a cell wins, silence loses to any answer, the centre is in its own cell", () => {
  const cells = W.wdCells([{ lat: 56.9, lon: 9.5, snr: -12 }, { lat: 56.90001, lon: 9.50001, snr: 4 }, { lat: 56.95, lon: 9.5, snr: null }, { lat: 56.9501, lon: 9.5, snr: -3 }, { lat: 57.2, lon: 9.5, snr: null }], 200);
  assert.equal(cells.length, 3);
  assert.deepEqual(cells.map(c => c.snr).sort(), [-3, 4, null].sort());
  for (const c of cells) { const k = W.wdCell(c.lat, c.lon, 200); assert.deepEqual(W.wdCellCentre(k, 200), { lat: c.lat, lon: c.lon }); }
});

await test("trip cell quality: strong from 0 dB, medium to -10 dB, weak below, silent without an answer (as in the app)", () => {
  assert.deepEqual([5, 0, -1, -10, -11, null].map(W.wdQuality), ["strong", "strong", "medium", "medium", "weak", "silent"]);
});


await test("what a trip found: points add up, best signal and farthest distance stay, passers-by have no point (as WarFound.kt)", () => {
  const f = new Map();
  W.wdFoundRecord(f, "a", -5, 1000, 100); W.wdFoundRecord(f, "a", 8, 4200, 200); W.wdFoundRecord(f, "a", 2, 900, 300);
  assert.deepEqual(f.get("a"), { addr: "a", points: 3, best: 8, far: 4200, first: 100 });
  W.wdFoundRecord(f, "b", 11, 4200, 10); W.wdFoundRecord(f, "c", 2, 6200, 20); W.wdFoundRecord(f, "z", 3, null, 5, false);
  assert.equal(f.get("z").points, 0); assert.equal(f.get("z").far, null);
  f.delete("z");
  W.wdFoundRecord(f, "d", -9, 11400, 30);
  assert.deepEqual(W.wdFoundSorted(f, "newest").map(x => x.addr), ["d", "a", "c", "b"].sort((x, y) => f.get(y).first - f.get(x).first));
  assert.deepEqual(W.wdFoundSorted(f, "strongest").map(x => x.addr), ["b", "a", "c", "d"]);
  assert.deepEqual(W.wdFoundSorted(f, "farthest").map(x => x.addr), ["d", "c", "a", "b"].sort((x, y) => f.get(y).far - f.get(x).far));
  const sum = W.wdFoundSummary(f, new Set(["c"]));
  assert.deepEqual(sum, { found: 4, fresh: 3, points: 6, best: 11, far: 11400 });
  assert.equal(W.wdKm(850), "850 m"); assert.equal(W.wdKm(4200), "4.2 km"); assert.equal(W.wdKm(null), "–");
  assert.equal(W.wdDb(11), "+11 dB"); assert.equal(W.wdDb(-6), "-6 dB"); assert.equal(W.wdDb(null), "–");
});

console.log(`\n${checks} war driving checks passed`);
