// The ingress shim of the web client (Home Assistant side menu): requests that start with "/" get the ingress prefix.
// Run: node tools/ingress_shim_test.mjs
import fs from "node:fs";
import vm from "node:vm";
const html = fs.readFileSync(new URL("../maarse-client/index.html", import.meta.url), "utf8");
const m = html.match(/<script>\r?\n\/\/ Home Assistant opens add-ons[\s\S]*?<\/script>/);
if (!m) throw new Error("the ingress shim was not found");
const code = m[0].replace(/^<script>/, "").replace(/<\/script>$/, "");

function run(pathname) {
  const calls = { fetch: [], xhr: [], ws: [] };
  class FakeWS { constructor(u, p) { calls.ws.push([u, p]); } }
  FakeWS.OPEN = 1;
  const win = {
    fetch: async (i) => { calls.fetch.push(typeof i === "string" ? i : i.url); },
    WebSocket: FakeWS,
  };
  const ctx = {
    window: win, location: new URL("http://ha.local:8123" + pathname), URL, Request,
    XMLHttpRequest: class { open(m, u) { calls.xhr.push(u); } },
  };
  ctx.WebSocket = FakeWS;
  vm.createContext(ctx);
  vm.runInContext(code.replace(/\bwindow\b/g, "globalThis.__w"), Object.assign(ctx, { __w: win }), {});
  return { win, calls, ctx };
}

let bad = 0;
const eq = (a, b, what) => { if (JSON.stringify(a) !== JSON.stringify(b)) { bad++; console.log("FAIL", what, JSON.stringify(a), "expected", JSON.stringify(b)); } else console.log("ok  ", what); };

// Outside ingress nothing changes.
{
  const { win, calls } = run("/index.html");
  eq(win.INGRESS, "", "no prefix outside ingress");
  win.fetch("/api/settings");
  eq(calls.fetch, ["/api/settings"], "fetch untouched outside ingress");
}
// Inside ingress.
{
  const pre = "/api/hassio_ingress/abc123_TOKEN-x";
  const { win, calls, ctx } = run(pre + "/");
  eq(win.INGRESS, pre, "prefix found");
  await win.fetch("/api/settings");
  await win.fetch(pre + "/api/settings");
  await win.fetch("https://other.example/x");
  await win.fetch("http://ha.local:8123/api/sensors");
  await win.fetch("http://ha.local:8123" + pre + "/api/sensors");
  await win.fetch(new Request("http://ha.local:8123/map/style-dark.json?x=1"));
  eq(calls.fetch, [pre + "/api/settings", pre + "/api/settings", "https://other.example/x", "http://ha.local:8123" + pre + "/api/sensors", "http://ha.local:8123" + pre + "/api/sensors", "http://ha.local:8123" + pre + "/map/style-dark.json?x=1"], "fetch gets the prefix once, also on a full address");
  new ctx.XMLHttpRequest().open("GET", "/map/tiles.pmtiles");
  eq(calls.xhr, [pre + "/map/tiles.pmtiles"], "XHR gets the prefix");
  new win.WebSocket("ws://ha.local:8123/ws", ["maarse", "maarse-key.k"]);
  new win.WebSocket("ws://elsewhere:9/ws");
  eq(calls.ws, [["ws://ha.local:8123" + pre + "/ws", ["maarse", "maarse-key.k"]], ["ws://elsewhere:9/ws", undefined]], "WebSocket gets the prefix on the same host only");
}
if (bad) process.exit(1);
console.log("OK  ingress shim");
