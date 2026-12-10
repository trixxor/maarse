// Runs "Are you OK?" and "A message's journey" of the web client in a real browser (headless Edge/Chrome) against a
// mock radio that answers messages and trace routes. No radio, no host, no network: the page is served from
// maarse-client/. The five minutes of grace are skipped by moving the trip's times.
//
//   node tools/trip_tools_browser_test.mjs [folder for screenshots]
//
// Checks: the pages and their buttons, what is sent and when, the warning, the alarm, the way on the map and in the
// list, and that every text of the pages has a Danish translation. Requires Node 22+.
import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import http from "node:http";
import { tmpdir } from "node:os";
import { join, extname } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../maarse-client/", import.meta.url));
const shots = process.argv[2];
if (shots) mkdirSync(shots, { recursive: true });
const browsers = [process.env.BROWSER, "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe", "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
  "/usr/bin/chromium", "/usr/bin/chromium-browser", "/usr/bin/google-chrome", "/usr/bin/microsoft-edge"].filter(Boolean);
const browser = browsers.find((b) => existsSync(b));
if (!browser) { console.log("SKIPPED: no Edge/Chrome/Chromium found (set BROWSER=<path>)"); process.exit(0); }
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let failed = 0;
const check = (c, m) => { console.log((c ? "  OK  " : "  FAIL ") + m); if (!c) failed++; };

const types = { ".html": "text/html", ".js": "text/javascript", ".json": "application/json", ".svg": "image/svg+xml", ".png": "image/png", ".css": "text/css" };
const da = readFileSync(join(root, "..", "i18n", "da.json"), "utf8");
const srv = http.createServer((q, r) => {
  const p = q.url.split("?")[0] === "/" ? "/index.html" : q.url.split("?")[0];
  const f = join(root, p.replace(/\.\./g, ""));
  if (p === "/i18n/index.json") { r.setHeader("content-type", "application/json"); r.end(JSON.stringify([{ code: "da", name: "Dansk" }])); return; }
  if (p === "/i18n/da.json") { r.setHeader("content-type", "application/json"); r.end(da); return; }
  if (!existsSync(f) || p.startsWith("/i18n/")) { r.statusCode = 404; r.end(); return; }
  r.setHeader("content-type", types[extname(f)] || "application/octet-stream"); r.end(readFileSync(f));
}).listen(0, "127.0.0.1");
await sleep(200);
const port = srv.address().port, dbg = 9700 + Math.floor(Math.random() * 200);
const tmp = mkdtempSync(join(tmpdir(), "maarse-trip-"));
const b = spawn(browser, ["--headless=new", `--remote-debugging-port=${dbg}`, `--user-data-dir=${tmp}`, "--no-first-run",
  "--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--autoplay-policy=no-user-gesture-required", "about:blank"], { stdio: "ignore" });
const cleanup = async () => { try { b.kill(); } catch {} srv.close(); await sleep(1000); try { rmSync(tmp, { recursive: true, force: true }); } catch {} };

// The mock radio: keeps what is sent, answers trace routes through two repeaters (one without a known position,
// the last leg over the internet) and takes messages.
const MOCK = `
window.M = { texts: [], traces: 0, silent: false };
const HILL = "00aa" + "11".repeat(14), SERVER = "00bb" + "22".repeat(14), PETER = "33".repeat(16), ANNA = "44".repeat(16);
window.MockT = class { constructor() { this.name = "Mock USB"; }
  async send(f) {
    const k = f[2], d = f.slice(3);
    if (k === 0x02) M.texts.push(new TextDecoder().decode(new Uint8Array(d.slice(18))));
    if (k === 0x20) {
      const req = d[0] | d[1] << 8; M.traces++;
      if (!M.silent) setTimeout(() => onEvent({ type: "trace", req, dest: PETER, path: [0x00aa, 0x00bb], out: [7, -9, 10], back: [10, -4, 8] }), 300);
    }
  } };
state.me = "aa".repeat(16);
state.nodeInfo.set(HILL, { addr: HILL, name: "Hill repeater", role: 1, position: { lat: 56.18, lon: 10.12 } });
state.nodeInfo.set(SERVER, { addr: SERVER, name: "Town server", role: 1 });
state.nodeInfo.set(PETER, { addr: PETER, name: "Peter", role: 0, position: { lat: 56.26, lon: 10.35 } });
state.nodeInfo.set(ANNA, { addr: ANNA, name: "Anna", role: 0 });
state.sharing = { lat: 56.15, lon: 10.0, prec: 3 };
store.set("first-start-done", true); store.set("map-online", false); store.set("checkin", null);
transport = new MockT(); setConnected(true, "Mock USB"); state.nameKnown = true; state.myName = "Test"; state.codeAsked = true;
navigator.geolocation.watchPosition = (ok) => { setTimeout(() => ok({ coords: { latitude: 56.1501, longitude: 10.2034, accuracy: 20 }, timestamp: Date.now() }), 50); return 1; };
"ok"`;

try {
  let targets;
  for (let i = 0; i < 40 && !targets; i++) { await sleep(300); try { targets = await (await fetch(`http://127.0.0.1:${dbg}/json`)).json(); } catch {} }
  const page = targets?.find((t) => t.type === "page");
  if (!page) throw new Error("could not control the browser");
  const ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((r, j) => { ws.onopen = r; ws.onerror = j; });
  let id = 0; const waiting = new Map(), errors = [];
  ws.onmessage = (e) => {
    const m = JSON.parse(e.data);
    if (m.id && waiting.has(m.id)) { waiting.get(m.id)(m); waiting.delete(m.id); }
    if (m.method === "Runtime.exceptionThrown") errors.push(m.params.exceptionDetails.exception?.description || m.params.exceptionDetails.text);
    // "Leave the page?" while a trip runs.
    if (m.method === "Page.javascriptDialogOpening") ws.send(JSON.stringify({ id: ++id, method: "Page.handleJavaScriptDialog", params: { accept: true } }));
  };
  const cdp = (method, params = {}) => new Promise((r) => { const i = ++id; waiting.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });
  const ev = async (expr) => { const m = await cdp("Runtime.evaluate", { expression: expr, awaitPromise: true, returnByValue: true }); if (m.result?.exceptionDetails) throw new Error(m.result.exceptionDetails.exception?.description || "eval failed: " + expr.slice(0, 80)); return m.result?.result?.value; };
  const shot = async (name) => { if (!shots) return; const m = await cdp("Page.captureScreenshot", { format: "png" }); writeFileSync(join(shots, name + ".png"), Buffer.from(m.result.data, "base64")); };
  const click = (t, where = ".xp button, .xp summary, .xp .sg-check, #ci-overlay button, #ci-bar button, dialog button, .modal button") => ev(`(() => { const b = [...document.querySelectorAll(${JSON.stringify(where)})].find(x => x.getClientRects().length && x.textContent.trim().replace(/^~/, "").startsWith(${JSON.stringify(t)}) && !x.disabled); if (!b) return false; b.click(); return true; })()`);
  const text = () => ev(`document.querySelector('.xp')?.innerText || ""`);
  const sent = () => ev("M.texts.slice()");
  await cdp("Runtime.enable"); await cdp("Page.enable");
  await cdp("Page.addScriptToEvaluateOnNewDocument", { source: `try { if (!localStorage.getItem("maarse:lang")) localStorage.setItem("maarse:lang", "en"); } catch {}` });

  const open = async (w, h, mobile) => {
    await cdp("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 1, mobile });
    await cdp("Page.navigate", { url: `http://127.0.0.1:${port}/index.html` });
    await sleep(1800);
    await ev(MOCK);
    await ev(`$("btn-experimental").click(); "ok"`);
    await sleep(400);
  };
  // Five minutes (or the whole interval) later, without waiting for them.
  const later = (field) => ev(`(() => { const t = ciTrip(); t.${field} -= ${field === "due" ? "t.everyMin * 60000" : "CI.GRACE_MS"}; ciKeep(t); ciRun(); return "ok"; })()`);

  for (const [name, w, h, mobile] of [["pc", 1200, 1000, false], ["phone", 390, 900, true]]) {
    console.log("== " + name + " ==");
    await open(w, h, mobile);
    await click("Are you OK?"); await sleep(300);
    let t = await text();
    check(/Pick a person who gets an alarm/.test(t) && /Peter/.test(t) && /Anna/.test(t) && !/Hill repeater/.test(t), "one sentence and the people, no repeaters");
    check(/This is not an emergency service/.test(t), "it says that it is not an emergency service");
    check((await sent()).length === 0, "nothing is sent by opening the page");
    await shot(name + "-1-ok-pick");
    await click("Peter"); await sleep(300);
    t = await text(); check(/Ask me every/.test(t) && /Start/.test(t) && /Keep this page open/.test(t), "interval, Start and the limit of the browser");
    await shot(name + "-2-ok-start");
    await click("30 min"); await sleep(200);
    await click("Start"); await sleep(400);
    let m = await sent();
    check(m.length === 1 && /check in every 30 min/.test(m[0]) && /not an emergency service/.test(m[0]), "the contact is told that it started: " + m[0]);
    t = await text(); check(/It is on\. ~?Peter gets an alarm/.test(t) && /I am OK/.test(t) && /29:5\d|30:00/.test(t), "running: countdown and the button");
    await shot(name + "-3-ok-running");
    await ev(`setView("status"); "ok"`); await sleep(1300);
    check(await ev(`!!$("ci-bar")`), "a small bar with I am OK on other pages");
    await shot(name + "-4-ok-bar");
    await later("due"); await sleep(400);
    check(await ev(`!!$("ci-overlay") && /gets an alarm in [45]:/.test($("ci-overlay").innerText)`), "the warning covers the page and counts down");
    check((await sent()).length === 1, "no alarm yet");
    await shot(name + "-5-ok-warning");
    await later("warnedAt"); await sleep(400);
    m = await sent();
    check(m.length === 2 && /^ALARM: no answer/.test(m[1]) && /Position 56\.15010, 10\.20340 at \d\d:\d\d/.test(m[1]), "the alarm has position and time: " + m[1]);
    check(await ev(`/The alarm has been sent/.test($("ci-overlay").innerText)`), "the person is told that it went out");
    await shot(name + "-6-ok-alarm");
    await sleep(2500);
    check((await sent()).length === 2, "not sent again at once");
    await click("I am OK"); await sleep(400);
    m = await sent();
    check(m.length === 3 && /ignore the alarm/.test(m[2]), "I am OK afterwards tells the contact");
    // A reload goes on where it was.
    await cdp("Page.navigate", { url: `http://127.0.0.1:${port}/index.html` }); await sleep(2200);
    check(await ev(`!!$("ci-bar")`), "after a reload the trip is still on");
    await ev(MOCK.replace('store.set("checkin", null);', ""));
    await ev(`$("btn-experimental").click(); "ok"`); await sleep(300);
    await click("Are you OK?"); await sleep(1300);
    await ev(`transport = null; ciRun(); "ok"`);
    await later("due"); await later("warnedAt"); await sleep(400);
    check((await ev("ciTrip().sends")) === 0 && (await sent()).length === 0, "without a connection nothing counts as sent");
    check(/cannot be sent: there is no connection/.test(await text()) || await ev(`!!$("ci-overlay")`), "and it is said");
    await ev(`transport = new MockT(); ciRun(); "ok"`); await sleep(300);
    check((await sent()).length === 1, "the alarm goes out when the connection is back");
    await click("Close"); await sleep(1300);
    await shot(name + "-7-ok-alarm-page");
    await click("End the trip"); await sleep(400);
    await shot(name + "-8-ok-end-ask");
    check(await click("End the trip", "button:not(.xp button)"), "ending is confirmed first");
    await sleep(400);
    m = await sent();
    check(/has ended\. I am fine/.test(m[m.length - 1]) && (await ev("ciTrip()")) === null, "the contact is told that it ended");

    await click("A message's journey"); await sleep(300);
    t = await text(); check(/See which way a message to someone takes/.test(t) && /Peter/.test(t), "journey: one sentence and the people");
    await click("Peter"); await sleep(300);
    check((await ev("M.traces")) === 0, "nothing is sent before the button");
    await shot(name + "-9-journey-start");
    await click("Show the way"); await sleep(2500);
    t = await text();
    check((await ev("M.traces")) === 1, "one trace per tap");
    check(/Through 2 stops/.test(t) && /Part of the way goes over the internet/.test(t) && /Weakest radio part: /.test(t), "summary in words");
    check(/Hill repeater/.test(t) && /Town server/.test(t) && /Position not known/.test(t) && /over the internet/.test(t) && /by radio: /.test(t), "the stops and the parts in a list");
    check(/1 stop has no known position and is not on the map/.test(t), "the stop without a position is said");
    check((await ev(`document.querySelectorAll('.jn-pin').length`)) === 3, "three numbered pins on the map");
    check((await ev(`jn.map?.getSource("jn") ? jnLines(jn.view.way).map(l => l.kind).join() : "no map"`)) === "radio,unknown", "lines: radio, then past the unknown stop");
    await shot(name + "-10-journey-way");
    await ev(`document.querySelector('.xp').parentElement.scrollTop = 99999; $("messages").scrollTop = 99999; "ok"`); await sleep(300);
    await shot(name + "-11-journey-list");
    await ev("M.silent = true; JN.TIMEOUT_MS = 1500; jn.view.at -= 20000; \"ok\""); await sleep(1300);
    await click("Show the way"); await sleep(3000);
    check(/No answer/.test(await text()) && (await ev("M.traces")) === 2, "no answer is said, and nothing is repeated");
    await shot(name + "-12-journey-no-answer");
    await ev("M.silent = false; jn.view.at -= 70000; \"ok\""); await sleep(1300);
    await click("Also send them"); await click("Show the way"); await sleep(1500);
    m = await sent();
    check(/^Test message from Må:rse/.test(m[m.length - 1]) && /Test message: sent, not confirmed yet/.test(await text()), "the optional test message");
  }

  console.log("== Dansk ==");
  await ev(`localStorage.setItem("maarse:lang", "da"); store.set("checkin", null); "ok"`);
  await open(390, 900, true);
  await sleep(800);
  const missing = new Set();
  const gather = async () => { await sleep(400); for (const x of await ev(`I18N.untranslated()`)) missing.add(x); };
  await ev(`xp.tab = "ok"; renderChat(); "ok"`); await gather();
  await ev(`ci.contact = "33".repeat(16); ciPaint(); "ok"`); await sleep(600); await gather();
  await shot("da-ok-start");
  await ev(`ciStartTrip(); document.querySelector('.xp details').open = true; "ok"`); await sleep(1200); await gather();
  await shot("da-ok-running");
  await later("due"); await sleep(1200); await gather();
  await shot("da-ok-warning");
  await later("warnedAt"); await sleep(1200); await gather();
  await ev(`ci.hidden = "alarm"; ciRun(); "ok"`); await sleep(1200); await gather();
  await shot("da-ok-alarm");
  const danish = await sent();
  check(danish.length === 2 && /^Er du okay\? er tændt/.test(danish[0]) && /^ALARM: intet svar/.test(danish[1]), "the messages are in the sender's language: " + danish[1]);
  await ev(`ciKeep(null); ciRun(); xp.tab = "journey"; renderChat(); "ok"`); await gather();
  await ev(`jn.target = "33".repeat(16); jn.test = true; jnLook(); "ok"`); await sleep(2500);
  await ev(`document.querySelector('.xp details').open = true; "ok"`); await sleep(1500); await gather();
  await shot("da-journey");
  const inPage = await ev(`[...document.querySelectorAll('.xp, #ci-overlay')].map(e => e.innerText).join("\\n")`);
  const known = await ev(`[...document.querySelectorAll('.xp [translate=no], .xp .maplibregl-map')].map(e => e.textContent.trim())`);
  const bad = [...missing].filter((x) => inPage.includes(x) && !known.includes(x) && !/^(Spectrum$|Fox hunt$|Mock USB$|Peter$|Anna$|Hill repeater$|Town server$|Start$|Test$|MapLibre|rse$)/.test(x));
  check(bad.length === 0, "every text of the two pages is translated" + (bad.length ? ": " + JSON.stringify(bad) : ""));
  const real = errors.filter((e) => !/WebGL|maplibre|AudioContext/i.test(e));
  check(real.length === 0, "no script errors" + (real.length ? ": " + real.join(" | ") : ""));
} catch (e) {
  console.log("  FAIL " + e.stack);
  failed++;
}
await cleanup();
console.log(failed ? `${failed} problem(s)` : "OK  trip tools in the browser");
process.exit(failed ? 1 : 0);
