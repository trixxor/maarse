// Runs antenna aiming, range walk and fox hunt of the web client in a real browser (headless Edge/Chrome) against a
// mock radio that answers scans and trace routes and moves its GPS. No radio, no host, no network: the page is served
// from maarse-client/. The waiting times are shortened for the test.
//
//   node tools/signal_tools_browser_test.mjs [folder for screenshots]
//
// Checks: the pages and their buttons, what is sent and that nothing is sent after leaving a page, the dots of a walk,
// saving, and that every text of the pages has a Danish translation. Requires Node 22+.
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
const tmp = mkdtempSync(join(tmpdir(), "maarse-signal-"));
const b = spawn(browser, ["--headless=new", `--remote-debugging-port=${dbg}`, `--user-data-dir=${tmp}`, "--no-first-run",
  "--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--autoplay-policy=no-user-gesture-required", "about:blank"], { stdio: "ignore" });
const cleanup = async () => { try { b.kill(); } catch {} srv.close(); await sleep(1000); try { rmSync(tmp, { recursive: true, force: true }); } catch {} };

// The mock radio: two repeaters answer scans (the signal goes up and down), a handheld answers trace routes.
const MOCK = `
window.M = { sent: [], scans: 0, traces: 0, relay: false, silent: false, lat: 56.1500, fix: true };
const HILL = "11".repeat(16), BARN = "22".repeat(16), PETER = "33".repeat(16);
window.MockT = class { constructor() { this.name = "Mock USB"; }
  async send(f) {
    const k = f[2], d = f.slice(3);
    M.sent.push(k);
    if (k === 0x48) {
      const n = M.scans++;
      setTimeout(() => onEvent({ type: "scanStarted", sent: true, radio: { sf: 9, freq: 869525000, bw: 250000, cr: 5, power: 14 } }), 30);
      if (!M.silent && !(n % 5 === 3)) setTimeout(() => {
        const s = [-9, -4, 1, 4, 6, 3][n % 6];
        onEvent({ type: "scanAnswer", addr: HILL, role: 1, snr: s, rssi: -105 + 4 * (n % 6), up: s - 2, moving: false });
        onEvent({ type: "scanAnswer", addr: BARN, role: 1, snr: -11, rssi: -112, up: -12, moving: false });
      }, 200);
    }
    if (k === 0x20) {
      const req = d[0] | d[1] << 8, n = M.traces++;
      if (!M.silent) setTimeout(() => onEvent({ type: "trace", req, dest: PETER, path: M.relay ? [4] : [], out: M.relay ? [1, 2] : [-3 + 3 * n], back: M.relay ? [3, 4] : [-6 + 3 * n] }), 200);
    }
    if (k === 0x09) { M.lat += 0.0009; onEvent({ type: "stats", items: M.fix ? [[1, 1], [116, Math.round(M.lat * 1e7)], [117, 102000000]] : [[1, 1]] }); }
  } };
state.me = "aa".repeat(16);
state.nodeInfo.set(HILL, { addr: HILL, name: "Hill repeater", role: 1, position: { lat: 56.1495, lon: 10.2000 } });
state.nodeInfo.set(BARN, { addr: BARN, name: "Barn repeater", role: 1 });
state.nodeInfo.set(PETER, { addr: PETER, name: "Peter's radio", role: 0 });
store.set("first-start-done", true); store.set("map-online", false); store.set("rangeWalks", []);
Object.assign(SIG, { EVERY_MS: 1500, WAIT_MS: 900, SEARCH_MS: 2500, RETRY_MS: 500, WALK_EVERY_MS: 1500 });
transport = new MockT(); setConnected(true, "Mock USB"); state.nameKnown = true; state.myName = "Test"; state.codeAsked = true;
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
  };
  const cdp = (method, params = {}) => new Promise((r) => { const i = ++id; waiting.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });
  const ev = async (expr) => { const m = await cdp("Runtime.evaluate", { expression: expr, awaitPromise: true, returnByValue: true }); if (m.result?.exceptionDetails) throw new Error(m.result.exceptionDetails.exception?.description || "eval failed: " + expr.slice(0, 80)); return m.result?.result?.value; };
  const shot = async (name) => { if (!shots) return; const m = await cdp("Page.captureScreenshot", { format: "png" }); writeFileSync(join(shots, name + ".png"), Buffer.from(m.result.data, "base64")); };
  const click = (t) => ev(`(() => { const b = [...document.querySelectorAll('.xp button, .xp summary')].find(x => x.offsetParent && x.textContent.trim().replace(/^~/, "").startsWith(${JSON.stringify(t)}) && !x.disabled); if (!b) return false; b.click(); return true; })()`);
  const text = () => ev(`document.querySelector('.xp').innerText`);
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
  // What went on the air: scans (0x48) and trace routes (0x20).
  const onAir = () => ev("M.sent.filter(k => k === 0x48 || k === 0x20).length");

  for (const [name, w, h, mobile] of [["pc", 1200, 1000, false], ["phone", 390, 900, true]]) {
    console.log("== " + name + " ==");
    await open(w, h, mobile);
    let t = await text();
    check(/Pick the repeater your antenna should point at/.test(t) && /Find repeaters/.test(t), "aiming: one sentence and one button");
    check((await onAir()) === 0, "nothing is sent by opening the page");
    await shot(name + "-1-aim-start");
    await click("Find repeaters"); await sleep(700);
    check(/Hill repeater/.test(await text()), "the repeaters that answer are listed");
    await shot(name + "-2-aim-found");
    await click("Hill repeater"); await sleep(5200);
    t = await text();
    check(/I hear it/.test(t) && /It hears me/.test(t) && /Best so far: \d+ %/.test(t), "the live meter shows both directions and the best");
    check((await onAir()) >= 3 && (await onAir()) <= 6, "one scan at a time (" + await onAir() + ")");
    await shot(name + "-3-aim-live");
    await ev(`$("btn-experimental") && setView("status"); "ok"`);
    const after = await onAir(); await sleep(3500);
    check((await onAir()) === after, "nothing more is sent after leaving the page");

    await ev(`$("btn-experimental").click(); "ok"`); await sleep(300);
    await click("Range walk"); await sleep(300);
    await ev(`sig.foundAt = 0; sigPaintAll(); "ok"`);
    t = await text(); check(/Choose a repeater, press Start/.test(t) && /Find repeaters/.test(t), "range walk: one sentence");
    await click("Other repeaters you know"); await sleep(200);
    await click("Hill repeater"); await sleep(300);
    await click("Start walk"); await sleep(11000);
    t = await text();
    check(/Reached/.test(t) && /Furthest green dot: \d+(\.\d)? (m|km) from the repeater/.test(t), "walk: legend and furthest green dot");
    const dots = await ev("sig.walk.dots.map(d => d.q).join()");
    check(dots.split(",").length >= 3 && /green/.test(dots), "walk: dots (" + dots + ")");
    await shot(name + "-4-walk-running");
    await click("Stop walk"); await sleep(600);
    t = await text(); check(/Save walk/.test(t) && /Export file/.test(t), "after stop: save and export");
    await click("Save walk"); await sleep(300);
    check((await ev(`store.get("rangeWalks", []).length`)) === 1, "the walk is saved");
    await click("Saved walks"); await sleep(200);
    await shot(name + "-5-walk-stopped");
    await ev("M.fix = false; wd.gps = null; sig.gps = null; navigator.geolocation.watchPosition = () => 1; \"ok\"");
    await click("Start walk"); await sleep(10000);
    check(/No position yet\. A computer often cannot tell exactly where it is/.test(await text()), "without a position it is said plainly");
    await shot(name + "-6-walk-no-position");
    await click("Stop walk");

    await click("Fox hunt"); await sleep(400);
    t = await text(); check(/Choose the radio you are looking for/.test(t) && /Peter's radio/.test(t), "fox hunt: choose a radio");
    await shot(name + "-7-fox-choose");
    await click("Peter's radio"); await sleep(200);
    await click("Start hunting"); await sleep(4500);
    t = await text(); check(/Warmer|About the same|First reading/.test(t) && /\d+ %/.test(t), "fox hunt: warmer or colder with a meter");
    await shot(name + "-8-fox-live");
    await click("Stop"); await sleep(300);
    await ev("M.relay = true; \"ok\""); await click("Peter's radio"); await sleep(200);
    await click("Start hunting"); await sleep(1800);
    check(/Not in direct reach/.test(await text()), "an answer through another radio is said");
    const n1 = await onAir(); await sleep(3000);
    check((await onAir()) === n1, "and nothing more is sent");
    await click("Choose another"); await ev("M.relay = false; M.silent = true; \"ok\"");
    await click("Peter's radio"); await sleep(200);
    const n2 = await onAir();
    await click("Start hunting"); await sleep(6000);
    check(/No answer/.test(await text()) && (await onAir()) === n2 + 1, "an unanswered search is sent once only");
    await shot(name + "-9-fox-not-found");
  }

  console.log("== Dansk ==");
  await ev(`localStorage.setItem("maarse:lang", "da"); "ok"`);
  await open(390, 900, true);
  await sleep(800);
  const missing = new Set();
  const gather = async () => { for (const x of await ev(`I18N.untranslated()`)) missing.add(x); };
  await gather(); await ev("sigFind(); \"ok\""); await sleep(700);
  if (!(await ev(`!!document.querySelector('.sg-live')`))) {
    await gather();
    await ev(`document.querySelector('.sg button.xp-row').click(); "ok"`);
  }
  await sleep(3500); await ev(`document.querySelector('.sg details').open = true; "ok"`); await sleep(1200); await gather();
  await shot("da-aim-live");
  await ev(`xp.tab = "walk"; sigReset(); sig.target.walk = "11".repeat(16); renderChat(); "ok"`); await sleep(300); await gather();
  await ev(`sigStartWalk(); "ok"`); await sleep(6000); await gather();
  await shot("da-walk");
  await ev(`sigStop(); sigPaintAll(); "ok"`); await sleep(600); await gather();
  await ev(`xp.tab = "fox"; sigReset(); sig.target.fox = ""; renderChat(); "ok"`); await sleep(300); await gather();
  await ev(`sig.target.fox = "33".repeat(16); sigStartMeter("fox"); "ok"`); await sleep(3500); await gather();
  await shot("da-fox");
  // Names, and texts of other parts of the page, are not this test's business.
  const known = await ev(`[...document.querySelectorAll('.xp [translate=no], .xp .maplibregl-map')].map(e => e.textContent.trim())`);
  const inPage = await ev(`document.querySelector('.xp').innerText`);
  const bad = [...missing].filter((x) => inPage && !known.includes(x) && !/^(Spectrum$|rse$|Mock USB$|Chats$|Mesh$|Stop$|Repeater$|Radio$|· -\d+ dBm$|MapLibre|Peter|Hill|Barn)/.test(x));
  check(bad.length === 0, "every text of the three pages is translated" + (bad.length ? ": " + JSON.stringify(bad) : ""));
  const real = errors.filter((e) => !/WebGL|maplibre|AudioContext/i.test(e));
  check(real.length === 0, "no script errors" + (real.length ? ": " + real.join(" | ") : ""));
} catch (e) {
  console.log("  FAIL " + e.stack);
  failed++;
}
await cleanup();
console.log(failed ? `${failed} problem(s)` : "OK  signal tools in the browser");
process.exit(failed ? 1 : 0);
