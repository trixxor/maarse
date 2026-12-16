// The web flasher's "erase everything" in a real browser (headless Edge/Chrome),
// with a pretend USB drive: what is written without the box, with it, after the
// second yes, and with a firmware file that cannot erase. No hardware is used.
//
//   node tools/flash_wipe_browser_test.mjs [screenshot.png]
//
// Requires Node 22+ (WebSocket).
import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import http from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import assert from "node:assert/strict";

const shot = process.argv[2];
const browser = [process.env.BROWSER, "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe", "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
  "/usr/bin/chromium", "/usr/bin/chromium-browser", "/usr/bin/google-chrome", "/usr/bin/microsoft-edge"].filter(Boolean).find(b => existsSync(b));
if (!browser) { console.log("SKIPPED: no Edge/Chrome/Chromium found (set BROWSER=<path>)"); process.exit(0); }

const file = p => readFileSync(new URL("../" + p, import.meta.url), "utf8");
const srv = http.createServer((q, r) => {
  const p = q.url.split("?")[0];
  const found = { "/flash.html": ["text/html", "maarse-client/flash.html"], "/i18n.js": ["text/javascript", "maarse-client/i18n.js"] }[p];
  if (!found) { r.statusCode = 404; return r.end(); }
  r.setHeader("content-type", found[0] + "; charset=utf-8");
  r.end(file(found[1]));
}).listen(0, "127.0.0.1");
const sleep = ms => new Promise(r => setTimeout(r, ms));
await sleep(100);

const dbg = 9700 + Math.floor(Math.random() * 200);
const tmp = mkdtempSync(join(tmpdir(), "maarse-wipe-"));
const b = spawn(browser, ["--headless=new", `--remote-debugging-port=${dbg}`, `--user-data-dir=${tmp}`, "--no-first-run", "--lang=en-US", "about:blank"], { stdio: "ignore" });

// The pretend drive, and two firmware files: one whose boot guard can erase.
const SETUP = `
window.drive = null;
window.showDirectoryPicker = async () => ({ getFileHandle: async (name) => name === "INFO_UF2.TXT"
  ? { getFile: async () => ({ text: async () => "UF2 Bootloader 0.6.1\\r\\nSoftDevice: not found" }) }
  : { createWritable: async () => ({ write: async d => { window.drive = d.slice(); }, close: async () => {} }) } });
window.firmware = canErase => {
  const pages = 40, out = new Uint8Array(pages * 512), v = new DataView(out.buffer);
  for (let i = 0; i < pages; i++) {
    [0x0A324655, 0x9E5D5157, 0x2000, 0x1000 + i * 256, 256, i, pages, 0xADA52840].forEach((w, k) => v.setUint32(i * 512 + 4 * k, w, true));
    out.fill(0xFF, i * 512 + 32, i * 512 + 288);
  }
  if (canErase) out.set(new TextEncoder().encode("MaarseWipeAll-01"), 32 + 16);
  return out;
};
window.choose = canErase => {
  const t = new DataTransfer();
  t.items.add(new File([firmware(canErase)], "maarse-xiao-nrf52840.uf2"));
  const input = document.getElementById("file");
  input.files = t.files;
  input.dispatchEvent(new Event("change"));
};
window.marked = () => drive && new TextDecoder().decode(drive.subarray((0x2F00 - 0x1000) / 256 * 512 + 32 + 0xF0).subarray(0, 16)) === "MaarseWipeAll-01";
document.querySelector('input[value="xiao-nrf52840"]').click();
"ok"`;

const errors = [];
try {
  let target;
  for (let i = 0; i < 50 && !target; i++) {
    await sleep(200);
    try { target = await (await fetch(`http://127.0.0.1:${dbg}/json/new?about:blank`, { method: "PUT" })).json(); } catch {}
  }
  const ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((r, j) => { ws.onopen = r; ws.onerror = j; });
  let id = 0;
  const waiting = new Map();
  ws.onmessage = e => {
    const m = JSON.parse(e.data);
    if (waiting.has(m.id)) { waiting.get(m.id)(m); waiting.delete(m.id); }
    if (m.method === "Runtime.exceptionThrown") errors.push(m.params.exceptionDetails.exception?.description || m.params.exceptionDetails.text);
  };
  const cdp = (method, params = {}) => new Promise(r => { const i = ++id; waiting.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });
  const ev = async x => (await cdp("Runtime.evaluate", { expression: x, awaitPromise: true, returnByValue: true })).result?.result?.value;
  const click = async sel => { await ev(`document.querySelector('${sel}').click()`); await sleep(150); };
  await cdp("Runtime.enable");
  await cdp("Emulation.setDeviceMetricsOverride", { width: 900, height: 1200, deviceScaleFactor: 1, mobile: false });
  await cdp("Page.navigate", { url: `http://127.0.0.1:${srv.address().port}/flash.html` });
  await sleep(1500);
  await ev(SETUP);
  const dialogOpen = () => ev(`document.getElementById("erase-dialog").open`);

  assert.equal(await ev(`document.getElementById("erase").checked`), false, "erasing is on by default");
  await ev(`choose(true)`); await sleep(200);
  await click("#nrf-write");
  assert.equal(await dialogOpen(), false);
  assert.equal(await ev(`drive && !marked()`), true, "an ordinary flash carried the erase request");

  await ev(`drive = null`);
  await click("#erase");
  await click("#nrf-write");
  assert.equal(await dialogOpen(), true, "no second question");
  assert.equal(await ev(`drive`), null, "written before the yes");
  if (shot) writeFileSync(shot, Buffer.from((await cdp("Page.captureScreenshot")).result.data, "base64"));
  await click("#erase-cancel");
  assert.equal(await ev(`drive`), null, "written after Cancel");
  await click("#nrf-write");
  await click("#erase-yes");
  assert.equal(await ev(`marked()`), true, "no erase request on the drive");
  assert.equal(await ev(`document.getElementById("erase").checked`), false, "still ticked after erasing");

  await ev(`choose(false)`); await sleep(200);
  await click("#erase");
  assert.equal(await ev(`["nrf-write","nrf-dfu","nrf-save"].every(i => document.getElementById(i).disabled)`), true, "an old file can be used to erase");
  assert.equal(await ev(`document.getElementById("erase-no").classList.contains("hidden")`), false);
  await click("#erase");
  assert.equal(await ev(`document.getElementById("nrf-write").disabled`), false);

  // ESP32-S3: no port is asked for before the yes.
  await ev(`window.asked = 0; Object.defineProperty(navigator, "serial", { configurable: true, value: { requestPort: async () => { asked++; throw new DOMException("none", "NotFoundError"); } } });
    document.querySelector('input[value="heltec-v4"]').click();
    const t = new DataTransfer(), u = new Uint8Array(0x20000); u[0] = 0xE9;
    t.items.add(new File([u], "maarse-heltec-v4.bin")); const f = document.getElementById("file"); f.files = t.files; f.dispatchEvent(new Event("change"));`);
  await sleep(200);
  await click("#erase");
  await click("#esp-go");
  assert.equal(await ev(`asked`), 0);
  assert.equal(await dialogOpen(), true);
  await click("#erase-yes");
  assert.equal(await ev(`asked`), 1);
  assert.deepEqual(errors, []);
  console.log("OK  web flasher: erase is off by default, asks twice, and only marks the file when chosen");
} finally {
  b.kill();
  srv.close();
  await sleep(1000);
  try { rmSync(tmp, { recursive: true, force: true }); } catch {}
}
process.exit(0);
