// Runs the guided radio setup and the first start of the web client in a real browser (headless Edge/Chrome) against a
// mock radio that answers the get/set commands. No radio, no host, no network: the page is served from maarse-client/.
//
//   node tools/setup_guide_browser_test.mjs [folder for screenshots]
//
// Checks: the steps in order, the name clash hint, the map click, the region suggestion, the Bluetooth code rules, the
// commands that are sent (and their values), the read-back after the run, and the first start. With a folder as argument
// it also saves screenshots at phone and PC width. Requires Node 22+ (WebSocket, fetch).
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
const ok = (m) => console.log("  OK  " + m);
const fail = (m) => { console.log("  FAIL " + m); failed++; };
const check = (c, m) => (c ? ok(m) : fail(m));

const types = { ".html": "text/html", ".js": "text/javascript", ".json": "application/json", ".svg": "image/svg+xml", ".png": "image/png", ".css": "text/css" };
// The Danish dictionary as the page gets it once i18n/pending-setup-guide.json has been merged into i18n/da.json. The test merges
// in memory (so it also proves that the pending file does not clash with da.json); the files themselves are not touched.
const readJson = (f) => JSON.parse(readFileSync(join(root, "..", "i18n", f), "utf8"));
const daBase = readJson("da.json"), daPending = readJson("pending-setup-guide.json");
const daMerged = { meta: daBase.meta, texts: { ...daBase.texts, ...daPending.texts } };
const daClash = Object.keys(daPending.texts).filter((k) => k in daBase.texts && daBase.texts[k] !== daPending.texts[k]);
const norm1 = (x) => x.replace(/\s+/g, " ").trim();
const DAV = Object.values(daMerged.texts).map(norm1);
// A Danish text with {0} placeholders counts as a pattern only if it has enough fixed text (a bare "{0} af {1}" would match anything).
const DAP = DAV.filter((x) => /\{\d+\}/.test(x) && x.replace(/\{\d+\}/g, "").trim().length >= 8).map((x) => "^" + x.split(/\{\d+\}/).map((p) => p.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join(".+?") + "$");
const srv = http.createServer((q, r) => {
  const p = q.url.split("?")[0] === "/" ? "/index.html" : q.url.split("?")[0];
  const f = join(root, p.replace(/\.\./g, ""));
  if (p === "/i18n/index.json") { r.setHeader("content-type", "application/json"); r.end(JSON.stringify([{ code: "da", name: "Dansk" }])); return; }
  if (p === "/i18n/da.json") { r.setHeader("content-type", "application/json"); r.end(JSON.stringify(daMerged)); return; }
  if (p.startsWith("/i18n/")) { r.statusCode = 404; r.end(); return; }
  if (!existsSync(f)) { r.statusCode = 404; r.end(); return; }
  r.setHeader("content-type", types[extname(f)] || "application/octet-stream"); r.end(readFileSync(f));
}).listen(0, "127.0.0.1");
await sleep(200);
const port = srv.address().port, dbg = 9400 + Math.floor(Math.random() * 300);
const tmp = mkdtempSync(join(tmpdir(), "maarse-guide-"));
const b = spawn(browser, ["--headless=new", `--remote-debugging-port=${dbg}`, `--user-data-dir=${tmp}`, "--no-first-run", "--disable-gpu", "about:blank"], { stdio: "ignore" });
let cleanup = () => { try { b.kill(); } catch {} srv.close(); setTimeout(() => { try { rmSync(tmp, { recursive: true, force: true }); } catch {} }, 1000); };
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
  const view = async (w, h, mobile) => cdp("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 1, mobile: !!mobile });
  // Click the button whose text is exactly t (inside the dialog), type into inputs, read the text.
  const click = (t) => ev(`(() => { const b = [...document.querySelectorAll('#wz-ov button, #fs-ov button')].find(x => x.textContent.trim() === ${JSON.stringify(t)} && !x.disabled); if (!b) return false; b.click(); return true; })()`);
  const typeIn = (sel, v) => ev(`(() => { const i = document.querySelector(${JSON.stringify(sel)}); if (!i) return false; i.value = ${JSON.stringify(v)}; i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
  const text = () => ev(`(document.querySelector('#wz-ov, #fs-ov') || document.body).innerText`);

  await cdp("Runtime.enable"); await cdp("Page.enable");
  // every page load starts in English, whatever language this computer uses (the language checks switch explicitly)
  await cdp("Page.addScriptToEvaluateOnNewDocument", { source: `try { localStorage.setItem("maarse:lang", "en"); } catch {}` });

  const MOCK = `
  window.R = { role: 0, name: "", prec: 0, lat: 0, lon: 0, site: { heightDm: 0, gainHdb: 0, txDbm: 14, owner: "" }, regions: "", admins: [], own: false, wifi: { enabled: false, ssid: "", peer: "", state: 0 }, sent: [] };
  window.MockT = class { constructor() { this.name = "Mock USB"; }
    async send(f) { const k = f[2], d = f.slice(3), R = window.R; R.sent.push(k);
      const i32 = (o) => (d[o] | d[o + 1] << 8 | d[o + 2] << 16 | d[o + 3] << 24) | 0, dec = new TextDecoder(), hex = (a) => [...a].map((x) => x.toString(16).padStart(2, "0")).join("");
      if (k == 0x10) R.role = d[0];
      else if (k == 0x24) { R.name = dec.decode(d); onEvent({ type: "name", name: R.name }); }
      else if (k == 0x22) { R.prec = d[0]; R.lat = i32(1) / 1e7; R.lon = i32(5) / 1e7; onEvent({ type: "sharing", prec: R.prec, lat: R.lat, lon: R.lon, telemetry: false }); }
      else if (k == 0x3a) { R.site = { heightDm: d[0] | d[1] << 8, gainHdb: (d[2] << 24) >> 24, txDbm: 14, owner: dec.decode(d.slice(4)) }; onEvent({ type: "site", ...R.site }); }
      else if (k == 0x11) { R.regions = dec.decode(d.slice(1)); onEvent({ type: "regions", strict: false, names: R.regions }); }
      else if (k == 0x0d) { R.admins = []; for (let o = 0; o + 16 <= d.length; o += 16) R.admins.push(hex(d.slice(o, o + 16))); onEvent({ type: "admins", list: R.admins }); }
      else if (k == 0x46) { R.own = true; R.pin = d[0] | d[1] << 8 | d[2] << 16 | d[3] << 24; onEvent({ type: "blePin", own: true }); }
      else if (k == 0x28) { const n = d[1]; R.wifi = { enabled: !!(d[0] & 1), ssid: dec.decode(d.slice(2, 2 + n)), peer: "nj01", state: 3 }; }
      else if (k == 0x25) onEvent({ type: "name", name: R.name });
      else if (k == 0x23) onEvent({ type: "sharing", prec: R.prec, lat: R.lat, lon: R.lon, telemetry: false });
      else if (k == 0x3b) onEvent({ type: "site", ...R.site });
      else if (k == 0x12) onEvent({ type: "regions", strict: false, names: R.regions });
      else if (k == 0x0e) onEvent({ type: "admins", list: R.admins });
      else if (k == 0x47) onEvent({ type: "blePin", own: R.own });
      else if (k == 0x29) onEvent({ type: "wifi", enabled: R.wifi.enabled, modem: false, state: R.wifi.state, ip: "192.168.1.9", ssid: R.wifi.ssid, peer: R.wifi.peer });
      else if (k == 0x09) onEvent({ type: "stats", items: [[1, 1], [7, R.role]] });
    } };
  state.me = "aa".repeat(16); state.nodeInfo.set("bb".repeat(16), { name: "Repeater" });
  store.set("own-devices", { me: "cc".repeat(16), local: true, devices: ["cc".repeat(16), "dd".repeat(16)], name: "Dennis" });
  store.set("person-name", "Dennis"); store.set("first-start-done", true);
  transport = new MockT(); setConnected(true, "Mock USB"); state.wifi = { enabled: false, ssid: "", peer: "", state: 0 }; state.nameKnown = true; state.myName = ""; state.codeAsked = true;
  "ok"`;

  for (const [label, w, h, mobile] of [["pc", 1200, 800, false], ["phone", 390, 800, true]]) {
    console.log("== " + label + " ==");
    await view(w, h, mobile);
    await cdp("Page.navigate", { url: `http://127.0.0.1:${port}/index.html` });
    await sleep(2000);
    await ev(MOCK);
    // the Mesh tab entry card
    await ev("wzOpen()");
    let t = await text();
    check(/Step 1 of 10/.test(t) && /What should this radio do\?/.test(t), "step 1 of 10: purpose");
    await shot(label + "-1-role");
    await click("Continue");
    t = await text(); check(/What is this radio called\?/.test(t), "step 2: name");
    await typeIn("#wz-ov input.wz-in", "Repeater");
    t = await text(); check(/already on the network/.test(t), "name clash hint for a radio heard before");
    await typeIn("#wz-ov input.wz-in", "Repeater Aalborg");
    t = await text(); check(/No other radio with this name/.test(t), "free name accepted");
    await shot(label + "-2-name");
    await click("Continue");
    t = await text(); check(/Who looks after it\?/.test(t) && /Dennis/.test(t) && /This computer/.test(t) && /Linked to your account/.test(t), "step 3: owner and the account's devices as administrators");
    await shot(label + "-3-owner");
    await click("Continue");
    t = await text(); check(/Where does it stand\?/.test(t), "step 4: place");
    // the street map (a plain stand-in style: the test has no tile server and needs no internet)
    await ev(`wzMapStyleLoad = async () => ({ version: 8, sources: {}, layers: [{ id: "bg", type: "background", paint: { "background-color": "#dfe8f0" } }] }); "ok"`);
    await ev("wzDraw()");   // the place step is already open: this starts the map with the stand-in style
    let glReady = false;
    for (let i = 0; i < 40 && !glReady; i++) { await sleep(250); glReady = await ev(`!!document.querySelector('.wz-map.gl .maplibregl-canvas')`); }
    check(glReady, "the street map (MapLibre, same component as the Map tab) opens on the place step");
    if (glReady) {
      const box = await ev(`(() => { const r = document.querySelector('.wz-map').getBoundingClientRect(); return [r.width, r.height, innerWidth, innerHeight]; })()`);
      if (mobile) check(box[1] >= 280 && box[1] >= box[3] * 0.4, "phone: the map is about half the screen height (" + Math.round(box[1]) + " of " + box[3] + " px)");
      else check(box[1] >= 320 && box[0] >= 500, "PC: the map fills the width and is at least 320 px high (" + Math.round(box[0]) + " x " + Math.round(box[1]) + " px)");
      const zb = await ev(`(() => { const f = s => { const r = document.querySelector(s)?.getBoundingClientRect(); return r ? [r.width, r.height] : null; }; return [f('.wz-map .maplibregl-ctrl-zoom-in'), f('.wz-map .maplibregl-ctrl-zoom-out')]; })()`);
      check(zb[0] && zb[1] && zb[0][0] >= 48 && zb[0][1] >= 48 && zb[1][0] >= 48 && zb[1][1] >= 48, "zoom + and - buttons exist and are at least 48 px");
      const z0 = await ev("WZG.map.getZoom()");
      await ev(`document.querySelector('.wz-map .maplibregl-ctrl-zoom-in').click()`); await sleep(900);
      const z1 = await ev("WZG.map.getZoom()");
      await ev(`document.querySelector('.wz-map .maplibregl-ctrl-zoom-out').click()`); await sleep(900);
      const z2 = await ev("WZG.map.getZoom()");
      check(z1 > z0 + 0.5 && z2 < z1 - 0.5, "the + and - buttons zoom the map (" + z0.toFixed(1) + ", " + z1.toFixed(1) + ", " + z2.toFixed(1) + ")");
      await ev(`WZG.map.jumpTo({ center: [9.919, 57.048], zoom: 16 })`); await sleep(500);
      check(await ev("WZG.map.getMaxZoom() >= 17 && WZG.map.getZoom() >= 16"), "the map zooms to street level (zoom 16 or more)");
      t = await text(); check(/OpenFreeMap/.test(t) && /requested from there/.test(t), "the hint names the tile source and says the viewed area is requested from it");
    }
    // click the map at Aalborg
    const pt = glReady
      ? await ev(`(() => { WZG.map.jumpTo({ center: [9.919, 57.048], zoom: 8 }); const s = document.querySelector('.wz-map'); s.scrollIntoView({ block: 'center' }); const q = WZG.map.project([9.919, 57.048]), r = s.getBoundingClientRect(); return [r.left + q.x, r.top + q.y]; })()`)
      : await ev(`(() => { const s = document.querySelector('.wz-mapsvg'); s.scrollIntoView({ block: 'center' }); const [x, y] = wzMapXY(57.048, 9.919), q = s.createSVGPoint(); q.x = x; q.y = y; const p = q.matrixTransform(s.getScreenCTM()); return [p.x, p.y]; })()`);
    await sleep(600);
    await cdp("Input.dispatchMouseEvent", { type: "mouseMoved", x: pt[0], y: pt[1] });
    await cdp("Input.dispatchMouseEvent", { type: "mousePressed", x: pt[0], y: pt[1], button: "left", clickCount: 1 });
    await cdp("Input.dispatchMouseEvent", { type: "mouseReleased", x: pt[0], y: pt[1], button: "left", clickCount: 1 });
    await sleep(300);
    const ll = await ev("[WZ.lat, WZ.lon].map(Number)");
    check(Math.abs(ll[0] - 57.048) < 0.05 && Math.abs(ll[1] - 9.919) < 0.08, "a click on the map sets the place " + ll.join(", "));
    if (glReady) check(await ev("!!document.querySelector('.wz-map .maplibregl-marker')"), "the pin is on the map");
    t = await text(); check(/In Nordjylland, Denmark/.test(t), "place is looked up as Nordjylland");
    await shot(label + "-4-place");
    await click("Continue");
    t = await text(); check(/How is the antenna mounted\?/.test(t) && /Skip/.test(t), "step 5: antenna, skippable");
    check(/Height above the ground where the mast stands, in metres\. Not above sea level\./.test(t) && /about 10 m/.test(t) && !/sea level\)/.test(t), "antenna step: height is above the ground, not sea level");
    check(/printed on the antenna or its box; 2 to 5 dBi is common/.test(t) && /how strongly the antenna focuses/.test(t), "antenna step: says what the gain is");
    check(["Indoors by a window, 2 m", "On a house roof, 8 m", "On a mast, 15 m"].every((x) => t.includes(x)), "antenna step: the three quick picks");
    await click("On a house roof, 8 m");
    await shot(label + "-5-mast");
    await click("Continue");
    t = await text(); check(/Which regions does it serve\?/.test(t), "step 6: regions");
    check(JSON.stringify(await ev("WZ.regions")) === '["dk","nordjylland"]', "dk and the found region are selected, the other four are not");
    await shot(label + "-6-region");
    await click("Continue");
    t = await text(); check(/How should it reach the network\?/.test(t), "step 7: connection");
    // the choices depend on the role (this run is a repeater)
    const offers = async () => ev(`[...document.querySelectorAll('#wz-ov .wz-opt')].map(o => o.querySelector('b').textContent + (o.querySelector('.wz-tag') ? ' [' + o.querySelector('.wz-tag').textContent + ']' : ''))`);
    check(JSON.stringify(await offers()) === JSON.stringify(["Wi-Fi [Recommended]", "Radio only"]), "connection, repeater: Wi-Fi (Recommended) and Radio only, no antenna for this computer " + JSON.stringify(await offers()));
    await ev("[...document.querySelectorAll('#wz-ov .wz-opt')].find(o => /Radio only/.test(o.innerText)).click()");
    await click("Continue");
    t = await text(); check(/Protect the radio/.test(t), "Wi-Fi step skipped, step 8: protect (" + (t.match(/Step \d+ of \d+/) || [""])[0] + ")");
    await typeIn('input[aria-label="New code"]', "123456"); await typeIn('input[aria-label="The same code again"]', "123456");
    t = await text(); check(/other than 123456/.test(t) && await ev("document.querySelector('#wz-ov .wz-foot .primary').disabled"), "123456 is refused");
    await typeIn('input[aria-label="New code"]', "482913"); await typeIn('input[aria-label="The same code again"]', "482913");
    t = await text(); check(/Code accepted/.test(t), "own code accepted");
    await shot(label + "-8-secure");
    await click("Continue");
    t = await text(); check(/Ready to set up/.test(t) && /Change/.test(t) && /Own code \(6 digits\)/.test(t), "review with a Change link on every row");
    await shot(label + "-9-review");
    await click("Set up the radio");
    for (let i = 0; i < 60 && !/Your radio is set up/.test(await text()); i++) await sleep(500);
    t = await text(); check(/Your radio is set up/.test(t), "the run finishes on the done screen");
    await shot(label + "-10-done");
    const R = await ev("window.R");
    check(R.role === 1 && R.name === "Repeater Aalborg" && R.prec === 2 && Math.abs(R.lat - 57.048) < 0.05, "role, name and place reached the radio");
    check(R.site.heightDm === 80 && R.site.gainHdb === 6 && R.site.owner === "Dennis", "antenna and owner reached the radio " + JSON.stringify(R.site));
    check(R.regions === "dk,nordjylland", "regions reached the radio: " + R.regions);
    check(R.admins.length === 2 && R.own && R.pin === 482913, "administrators and the Bluetooth code reached the radio");
    check(!R.sent.includes(0x28), "no Wi-Fi command was sent for 'Radio only'");
    // the failure screen (Wi-Fi) as the run would show it
    await ev(`wzClose(); WZ.open = true; WZ.link = "wifi"; WZ.ssid = "Hjemmenet"; WZ.items = [["Saving the settings on the radio","done"],["Restarting the radio","done"],["Reconnecting to the radio","done"],["Checking what the radio kept","done"],["Joining Wi-Fi “Hjemmenet”","bad"],["Connecting to the Må:rse network","wait"]].map(([t,s]) => ({t,s,n:""})); WZ.msg = "The radio could not join “Hjemmenet”"; WZ.joinFail = true; wzGo("fail")`);
    t = await text(); check(/Try this/.test(t) && /Wi-Fi is the only step left/.test(t), "failure screen for Wi-Fi");
    await shot(label + "-11-fail");
    await ev("wzClose()");
    // Wi-Fi step
    await ev(`WZ.open = true; WZ.link = "wifi"; wzGo("wifi")`);
    await shot(label + "-7-wifi");
    await ev("wzClose()");
    // the connection choices for every role, with and without Wi-Fi hardware, and the reset when the role changes
    const offerOf = (role, wifi) => ev(`(() => { wzClose(); WZ.open = true; WZ.role = ${JSON.stringify(role)}; state.wifi = ${wifi ? '{ enabled: false, ssid: "", peer: "", state: 0 }' : "null"}; wzGo("link"); return [...document.querySelectorAll('#wz-ov .wz-opt')].map(o => o.querySelector('b').textContent + (o.querySelector('.wz-tag') ? ' [' + o.querySelector('.wz-tag').textContent + ']' : '')).concat(document.querySelector('#wz-ov .wz-note') ? ['NOTE'] : []); })()`);
    const J = JSON.stringify;
    check(J(await offerOf("repeater", true)) === J(["Wi-Fi [Recommended]", "Radio only"]), "connection, repeater with Wi-Fi: Wi-Fi (Recommended), Radio only");
    check(J(await offerOf("relay", true)) === J(["Wi-Fi [Recommended]", "Radio only"]), "connection, relay with Wi-Fi: the same as a repeater");
    check(J(await offerOf("own", true)) === J(["Antenna for this computer [Recommended]", "Wi-Fi", "Radio only"]), "connection, own radio with Wi-Fi: antenna for this computer (Recommended), Wi-Fi, Radio only");
    check(J(await offerOf("repeater", false)) === J(["Radio only [Recommended]", "NOTE"]), "connection, repeater without Wi-Fi: only Radio only, plus the note");
    check(J(await offerOf("own", false)) === J(["Antenna for this computer [Recommended]", "Radio only", "NOTE"]), "connection, own radio without Wi-Fi: antenna for this computer and Radio only, plus the note");
    // a link that the new role does not offer is reset to the recommended one, and nothing of it reaches the plan
    await ev(`(() => { wzClose(); WZ.open = true; state.wifi = { enabled: false, ssid: "", peer: "", state: 0 }; WZ.role = "own"; wzGo("link"); [...document.querySelectorAll('#wz-ov .wz-opt')].find(o => /Antenna for this computer/.test(o.innerText)).click(); })()`);
    check(await ev(`WZ.link === "here" && wzOrder().includes("link") && !wzOrder().includes("wifi")`), "own radio: 'Antenna for this computer' chosen");
    await ev(`WZ.role = "repeater"`);
    check(await ev(`wzOrder() && WZ.link === "wifi" && wzOrder().includes("wifi")`), "role changed to repeater: the antenna choice is reset to Wi-Fi (the recommended one) and the Wi-Fi step is back");
    await ev(`WZ.role = "own"; wzGo("link"); [...document.querySelectorAll('#wz-ov .wz-opt')].find(o => /Radio only/.test(o.innerText)).click(); WZ.role = "relay"; wzOrder()`);
    check(await ev(`WZ.link === "none"`), "a choice that the new role still offers (Radio only) is kept");
    await ev(`WZ.role = "own"; wzGo("link"); [...document.querySelectorAll('#wz-ov .wz-opt')].find(o => /Antenna for this computer/.test(o.innerText)).click(); WZ.role = "repeater"; WZ.skipped = []; wzOrder(); WZ.ssid = "Hjemmenet"; WZ.pw = "x"; wzGo("review")`);
    t = await text(); check(/Connects by/.test(t) && /Wi-Fi “Hjemmenet”/.test(t) && !/Antenna for this computer/.test(t), "review follows the reset link: Wi-Fi, nothing from the old option");
    await ev("wzClose(); WZ.linkPicked = false; WZ.role = 'repeater'");
    // the street map falls back to the outline when it cannot load (here: the libraries fail), and says so
    await ev(`window.OrigLibs = mapLoadLibs; wzClose(); mapLoadLibs = () => Promise.reject(new Error("offline")); WZ.open = true; WZ.lat = ""; WZ.lon = ""; wzGo("place")`);
    await sleep(700);
    t = await text();
    check(await ev("!!document.querySelector('.wz-mapsvg') && !document.querySelector('.wz-map.gl')") && /only the outline of Denmark is shown/.test(t), "map cannot load: the outline map is used and a hint says so");
    await shot(label + "-4-place-outline");
    await ev("mapLoadLibs = window.OrigLibs; wzClose()");
    // language: Danish shows a fully Danish guide and first start, English a fully English one
    const SAME = /^Ændr .+|^\d+(\.\d+)? m · \d+(\.\d+)? dBi$|^(Wi-Fi|Repeater|Relay|Heltec V4|Må:rse|M:|OpenFreeMap|dBi|USB|Bluetooth|MeshCore|LoRa|[A-Za-z]{0,3})$|Dennis|Aalborg|Hjemmenet|123456|482913|nordjylland|midtjylland|syddanmark|sjaelland|hovedstaden|^dk$/;
    const walk = async (lang) => {
      await ev(`(async () => { await I18N.setLanguage(${J(lang)}); })()`); await sleep(500);
      const seen = [];
      const grab = async (where) => {
        if (lang !== "da") return;   // English has no dictionary: nothing to compare with
        // Every sentence on screen (and every placeholder / label) must be a Danish text from the merged dictionary, or follow one with
        // a {0} placeholder. A paragraph that is only partly translated is therefore caught as well.
        const r = await ev(`(() => { const d = document.querySelector('#wz-ov, #fs-ov'); if (!d) return []; const out = [], norm = x => x.replace(/\\s+/g, ' ').trim();
          const ok = v => window.DAV.has(v) || window.DAP.some(re => re.test(v));
          const test = (v, tag) => { v = norm(v); if (!/[A-Za-z]{3}/.test(v)) return; for (const s of v.split(/(?<=[.!?])(?<!E\\.g\\.) (?=\\S)/)) if (!ok(s) && !ok(v)) out.push(tag + s); };
          const w = document.createTreeWalker(d, NodeFilter.SHOW_TEXT);
          for (let n = w.nextNode(); n; n = w.nextNode()) if (n.parentElement.offsetParent && !n.parentElement.closest('[translate=no],script,style')) test(n.nodeValue, '');
          for (const e of d.querySelectorAll('[placeholder],[aria-label],[title]')) for (const a of ['placeholder', 'aria-label', 'title']) { const v = e.getAttribute(a); if (v && !e.closest('[translate=no]')) test(v, a + ': '); }
          return out; })()`);
        for (const v of r) if (!SAME.test(v.replace(/^[a-z-]+: /, ""))) seen.push(where + ": " + v);
      };
      await ev(`window.DAV = new Set(${J(DAV)}); window.DAP = ${J(DAP)}.map(x => new RegExp(x)); wzClose(); state.wifi = { enabled: false, ssid: "", peer: "", state: 0 }; WZ.open = true; WZ.name = "Repeater Aalborg"; WZ.lat = "57.048"; WZ.lon = "9.919"; WZ.regions = ["dk", "nordjylland"]; WZ.ssid = "Hjemmenet"; WZ.b1 = WZ.b2 = "482913"; WZ.admins = new Map(); "ok"`);
      for (const role of ["repeater", "own"]) {
        await ev(`WZ.role = ${J(role)}; WZ.linkPicked = false;`);
        for (const s of await ev("wzOrder()")) { await ev(`wzGo(${J(s)})`); await sleep(role === "repeater" && s === "place" ? 1800 : 60); await grab(role + "/" + s); }
      }
      await ev(`WZ.items = [["Saving the settings on the radio","done"],["Joining Wi-Fi “Hjemmenet”","bad"]].map(([t,s]) => ({t,s,n:""})); WZ.msg = "The radio could not join “Hjemmenet”"; WZ.joinFail = true; WZ.link = "wifi";`);
      for (const s of ["run", "done", "fail"]) { await ev(`wzGo(${J(s)})`); await grab(s); }
      await ev(`wzClose(); transport = null; setConnected(false); transport = new MockT(); state.nameKnown = true; FS.open = false; FS.name = "Dennis"; fsOpen(); "ok"`);
      for (const s of ["welcome", "uname", "use", "acct", "radioask", "ready"]) { await ev(`fsGo(${J(s)})`); await grab("first-start/" + s); }
      await ev(`fsClose(); store.set("first-start-done", true)`);
      return seen;
    };
    const daSeen = await walk("da");
    check(daSeen.length === 0, "Danish: every text of the guide and the first start is Danish" + (daSeen.length ? " - missing: " + J(daSeen) : ""));
    let da = ""; for (const s of ["role", "link"]) { await ev(`wzClose(); WZ.open = true; wzGo(${J(s)})`); da += await text(); }
    check(/Formål/i.test(da) && /Forbindelse/i.test(da) && /Fortsæt/.test(da) && /Hvad skal denne radio gøre/.test(da) && !/What should this radio do|Purpose|Continue/i.test(da), "Danish: phase names, headings and buttons are all Danish");
    await ev(`wzClose(); wzOpen(); wzGo("role")`); await sleep(100);
    await shot(label + "-1-role-da");
    await ev("wzClose()");
    await walk("en");
    await ev(`wzClose(); WZ.open = true; wzGo("link")`);
    const en = await text(); check(/Connection/i.test(en) && !/Forbindelse|Fortsæt|Tilbage/i.test(en), "English: the guide is English");
    await ev("wzClose(); WZ.open = false");
    check(daClash.length === 0, "i18n/pending-setup-guide.json has no entry that gives a different Danish text than i18n/da.json" + (daClash.length ? ": " + daClash.join(" | ") : ""));
    // first start
    await ev(`store.set("first-start-done", false); state.myName = ""; transport = null; setConnected(false); transport = new MockT(); state.nameKnown = true; nameGate(); "ok"`);
    t = await text(); check(/Welcome to Må:rse/.test(t) && /Get started/.test(t), "first start: welcome");
    await shot(label + "-fs-1-welcome");
    await click("Get started");
    await typeIn("#fs-ov input.wz-in", "Dennis");
    await shot(label + "-fs-2-name");
    await click("Continue");
    t = await text(); check(/How will you use Må:rse\?/.test(t), "first start: how will you use");
    await click("Continue");
    t = await text(); check(/Do you have a Må:rse radio\?/.test(t), "first start: radio question (no account step on a radio connection)");
    await shot(label + "-fs-3-radioask");
    await ev("document.querySelectorAll('#fs-ov .wz-opt')[1].click()"); await click("Continue");
    t = await text(); check(/You are all set/.test(t), "first start: ready");
    await click("Open Må:rse");
    check(await ev("store.get('first-start-done', false) && !document.getElementById('fs-ov')"), "first start is remembered and closes");
  }
  check(errors.length === 0, "no script errors" + (errors.length ? ": " + errors.join(" | ") : ""));
} catch (e) { fail(e.stack || e.message); }
cleanup();
console.log(failed ? failed + " failed" : "all checks passed");
process.exit(failed ? 1 : 0);
