// Real network view: the war driving layer. Where radios on the road have heard repeaters and anchors, from the same
// servers the view already reads (the list in the Servers card). With "My war driving key" a person also sees their
// own points at once. The requests are in docs/reference/war-driving-api.md. This page is static (GitHub Pages): it
// only reads from the servers, and the key stays in this browser.
(function () {
  // <war-driving-map>
  // Plain code without the page, checked by tools/war_driving_map_test.mjs.
  const PLACEMENTS = { inside: "Inside the car", roof: "On the roof", outside: "Outside, elsewhere", on_foot: "On foot or bicycle" };
  const ANTENNAS = { builtin: "Built-in", stick: "Stick antenna", magnetic: "Magnetic mount", outdoor: "Outdoor antenna", other: "Other antenna" };
  const COLOURS = { strong: "#16a34a", medium: "#eab308", weak: "#dc2626", silent: "#94a3b8" };
  const MINE_PAGES = 100;     // at most 500,000 own points in one reading
  const LINE_UNKNOWN = "#5b8def";   // a line whose strength the server did not say

  // The corner radius of the cells to ask for: small cells when zoomed in.
  const radiusFor = (zoom) => (zoom >= 12 ? 250 : zoom >= 9 ? 1000 : 5000);
  const quality = (snr) => (snr == null ? "silent" : snr >= 0 ? "strong" : snr >= -10 ? "medium" : "weak");

  // The grid of the Android app and the server (CarMap.kt, hex.rs): one grid for each degree of latitude, hexagons
  // with a pointed top, 110,570 m per degree of latitude.
  const metresPerLon = (band) => 111320 * Math.cos((band + 0.5) * Math.PI / 180);
  function cellOf(lat, lon, radius, band = Math.floor(lat)) {
    const x = lon * metresPerLon(band), y = lat * 110570;
    const q = (Math.sqrt(3) / 3 * x - y / 3) / radius, r = 2 / 3 * y / radius;
    let rq = Math.round(q), rr = Math.round(r);
    const rs = Math.round(-q - r), dq = Math.abs(rq - q), dr = Math.abs(rr - r), ds = Math.abs(rs - (-q - r));
    if (dq > dr && dq > ds) rq = -rr - rs; else if (dr > ds) rr = -rq - rs;
    return { band, q: rq + 0, r: rr + 0 };
  }
  const centreOf = (c, radius) => ({ lat: radius * 1.5 * c.r / 110570, lon: radius * Math.sqrt(3) * (c.q + c.r / 2) / metresPerLon(c.band) });
  // The six corners of the cell whose centre the server gives, rounded to four decimals. A cell reaches at most one
  // radius outside its degree of latitude, so only near a whole degree does another grid come into question: then the
  // one whose centre rounds to the given one, else the closest.
  function corners(lat, lon, radius) {
    const own = Math.floor(lat), reach = radius * 1.5 / 110570;
    const round = (v) => Math.round(v * 10000) / 10000;
    let best = null, off = Infinity;
    for (const band of [own, own - 1, own + 1]) {
      if (lat < band - reach || lat > band + 1 + reach) continue;
      const c = cellOf(lat, lon, radius, band), m = centreOf(c, radius);
      const exact = round(m.lat) === round(lat) && round(m.lon) === round(lon);
      const d = exact ? -1 : Math.hypot((m.lat - lat) * 110570, (m.lon - lon) * metresPerLon(band));
      if (d < off) { off = d; best = { c, m }; }
    }
    const scale = metresPerLon(best.c.band);
    return Array.from({ length: 6 }, (_, i) => {
      const a = (30 + 60 * i) * Math.PI / 180;
      return [best.m.lat + radius * Math.sin(a) / 110570, best.m.lon + radius * Math.cos(a) / scale];
    });
  }

  const num = (v) => typeof v === "number" && Number.isFinite(v);
  const place = (p) => num(p?.lat) && num(p?.lon) && Math.abs(p.lat) <= 90 && Math.abs(p.lon) <= 180;
  // Each node of a cell with how well it was heard. An older server names the nodes only.
  function parseHeard(c) {
    if (Array.isArray(c.heard)) {
      return c.heard.filter((h) => typeof h?.node === "string" && num(h.snr))
        .map((h) => ({ node: h.node, snr: h.snr, rssi: num(h.rssi) ? h.rssi : null, points: +h.points || 0 }));
    }
    return (Array.isArray(c.nodes) ? c.nodes : []).map((n) => ({ node: String(n), snr: null, rssi: null, points: 0 }));
  }
  // Adds what one source says of a node to what is known: the best SNR with the strength measured with it.
  function addHeard(into, h) {
    const have = into.get(h.node);
    if (!have) { into.set(h.node, { ...h }); return; }
    have.points += h.points || 0;
    if (h.snr != null && (have.snr == null || h.snr > have.snr)) {
      have.snr = h.snr; have.rssi = h.rssi;
      if ("snr_up" in h) have.snr_up = h.snr_up ?? have.snr_up;
    } else if ("snr_up" in h && have.snr_up == null) have.snr_up = h.snr_up;
  }
  // What a server answers is only trusted as far as it has the right shape.
  function parseCells(json) {
    if (!Array.isArray(json?.cells)) throw new Error("answered something else");
    return json.cells.filter(place).map((c) => ({
      lat: c.lat, lon: c.lon, snr: num(c.snr) ? c.snr : null, points: +c.points || 0, silent: +c.silent || 0,
      nodes: Array.isArray(c.nodes) ? c.nodes.map(String) : [],
      heard: parseHeard(c),
      equipment: Array.isArray(c.equipment) ? c.equipment.map((e) => ({ antenna: String(e?.antenna), placement: String(e?.placement), points: +e?.points || 0 })) : [],
      last: String(c.last || ""),
    }));
  }
  // The same cell from several servers is shown once.
  function mergeCells(lists) {
    const all = new Map();
    for (const c of lists.flat()) {
      const key = c.lat.toFixed(4) + "," + c.lon.toFixed(4), have = all.get(key);
      if (!have) { all.set(key, { ...c, key, nodes: [...c.nodes], heard: c.heard.map((h) => ({ ...h })), equipment: c.equipment.map((e) => ({ ...e })) }); continue; }
      have.snr = have.snr == null ? c.snr : c.snr == null ? have.snr : Math.max(have.snr, c.snr);
      have.points += c.points; have.silent += c.silent;
      have.nodes = [...new Set([...have.nodes, ...c.nodes])];
      const heard = new Map(have.heard.map((h) => [h.node, h]));
      for (const h of c.heard) addHeard(heard, h);
      have.heard = [...heard.values()];
      for (const e of c.equipment) {
        const same = have.equipment.find((x) => x.antenna === e.antenna && x.placement === e.placement);
        if (same) same.points += e.points; else have.equipment.push({ ...e });
      }
      if (c.last > have.last) have.last = c.last;
    }
    return [...all.values()];
  }
  function parseMine(json) {
    if (!Array.isArray(json?.points)) throw new Error("answered something else");
    return { points: json.points.filter((p) => place(p) && typeof p.id === "string"), next: num(json.next) ? json.next : null, more: json.more === true };
  }
  // Reads own points from [since] on, page by page, into [into]. [get] fetches one page's JSON.
  async function readPages(get, since, into) {
    for (let i = 0; i < MINE_PAGES; i++) {
      const page = parseMine(await get(since));
      for (const p of page.points) into.set(p.id, p);
      const more = page.more && page.next != null && page.next > since;
      if (page.next != null) since = page.next;
      if (!more) break;
    }
    return since;
  }
  const matches = (p, placement, antenna) => (!placement || p.equipment?.placement === placement) && (!antenna || p.equipment?.antenna === antenna);
  // The key goes over https, or over plain http only to this computer or a private network.
  function mayHaveKey(server) {
    let u; try { u = new URL(server); } catch { return false; }
    if (u.username || u.password) return false;
    return u.protocol === "https:" || (u.protocol === "http:" && /^(localhost|127(\.\d+){3}|10(\.\d+){3}|192\.168(\.\d+){2}|172\.(1[6-9]|2\d|3[01])(\.\d+){2}|\[::1\])$/.test(u.hostname));
  }
  const bboxOf = (south, west, north, east) => {
    const clamp = (v, m) => Math.max(-m, Math.min(m, v)).toFixed(5);
    return [clamp(west, 180), clamp(south, 90), clamp(east, 180), clamp(north, 90)].join(",");
  };
  // Whether a place lies inside a polygon of [lat, lon] corners (a ray to the east crosses the edge an odd number of times).
  function inside(lat, lon, ring) {
    let odd = false;
    for (let i = 0, j = ring.length - 1; i < ring.length; j = i++) {
      const [a, b] = ring[i], [c, d] = ring[j];
      if ((a > lat) !== (c > lat) && lon < b + (lat - a) / (c - a) * (d - b)) odd = !odd;
    }
    return odd;
  }
  // ---------- the lines from a place to the nodes heard there ----------
  // Metres between two places over the ground (haversine).
  function distance(aLat, aLon, bLat, bLon) {
    const rad = Math.PI / 180;
    const h = Math.sin((bLat - aLat) * rad / 2) ** 2 + Math.cos(aLat * rad) * Math.cos(bLat * rad) * Math.sin((bLon - aLon) * rad / 2) ** 2;
    return 2 * 6371008.8 * Math.asin(Math.min(1, Math.sqrt(h)));
  }
  // The compass direction from the first place to the second.
  function compass(aLat, aLon, bLat, bLon) {
    const rad = Math.PI / 180, d = (bLon - aLon) * rad;
    const y = Math.sin(d) * Math.cos(bLat * rad);
    const x = Math.cos(aLat * rad) * Math.sin(bLat * rad) - Math.sin(aLat * rad) * Math.cos(bLat * rad) * Math.cos(d);
    const degrees = (Math.atan2(y, x) / rad + 360) % 360;
    return ["N", "NE", "E", "SE", "S", "SW", "W", "NW"][Math.round(degrees / 45) % 8];
  }
  const distanceText = (m) => (m < 10 ? Math.round(m) + " m" : m < 995 ? Math.round(m / 10) * 10 + " m" : m < 9950 ? (m / 1000).toFixed(1) + " km" : Math.round(m / 1000) + " km");
  // One link for each node heard, the strongest first. [where] gives a node's position, or nothing.
  function linksFrom(from, heard, where) {
    return heard.map((h) => {
      const at = where(h.node), to = at && place(at) ? at : null;
      return { ...h, to, metres: to ? distance(from.lat, from.lon, to.lat, to.lon) : null, direction: to ? compass(from.lat, from.lon, to.lat, to.lon) : null };
    }).sort((a, b) => (b.snr ?? -999) - (a.snr ?? -999));
  }
  const linkText = (l, name) => [name, l.snr == null ? null : `SNR ${l.snr} dB`, l.rssi == null ? null : `${l.rssi} dBm`,
    l.metres == null ? null : `${distanceText(l.metres)} ${l.direction}`].filter(Boolean).join(" · ");
  // A scan hears several nodes in one place, each saved as a point of its own: everything heard within SPOT metres of
  // [point] on the same trip.
  const SPOT = 25;
  function heardAt(points, point) {
    const heard = new Map();
    for (const p of points) {
      if (p.trip !== point.trip || p.kind === "silent" || !p.node || !num(p.snr) || distance(point.lat, point.lon, p.lat, p.lon) > SPOT) continue;
      addHeard(heard, { node: String(p.node), snr: p.snr, rssi: num(p.rssi) ? p.rssi : null, points: 1, snr_up: num(p.snr_up) ? p.snr_up : null });
    }
    return [...heard.values()].sort((a, b) => b.snr - a.snr);
  }
  const pure = { distance, compass, distanceText, linksFrom, linkText, heardAt, inside, PLACEMENTS, ANTENNAS, COLOURS, radiusFor, quality, cellOf, centreOf, corners, parseCells, mergeCells, parseMine, readPages, matches, mayHaveKey, bboxOf };
  // </war-driving-map>

  const dk = window.DKSim;
  if (!dk || !dk.map) return;
  const map = dk.map;
  const $ = (id) => document.getElementById(id);
  const esc = (t) => String(t ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
  const STORE = "maarse.realworld.servers", DEFAULT_COLLECTOR = "https://nj01.dk.eu.maarse.dk";
  const ON_STORE = "maarse.wardriving.on", KEY_STORE = "maarse.wardriving.key";
  const CELLS_EVERY = 60000, MINE_EVERY = 15000, MINE_AGAIN = 300000;
  const hosts = () => {
    try { const v = JSON.parse(localStorage.getItem(STORE) || "[]"); if (Array.isArray(v) && v.length) return v; } catch { /* storage blocked */ }
    return [DEFAULT_COLLECTOR];
  };
  const load = (k, d) => { try { return JSON.parse(localStorage.getItem(k)) ?? d; } catch { return d; } };
  const save = (k, v) => { try { if (v == null) localStorage.removeItem(k); else localStorage.setItem(k, JSON.stringify(v)); return true; } catch { return false; } };

  const S = {
    real: false, on: load(ON_STORE, false) === true, placement: "", antenna: "", span: "month",
    cells: new Map(), radius: 0, cellRequest: 0, tops: [],
    key: load(KEY_STORE, null),   // { server, key }
    mine: new Map(), since: 0, fullAt: 0, dots: new Map(), keyRound: 0, mineBusy: false, mineStopped: false,
    timers: [], moved: 0,
    shown: null, view: null,   // what is chosen ({ dot: id } or { cell: key }), and its text and lines
  };

  const style = document.createElement("style");
  style.textContent = `
    #wd-card { left:54px; top:84px; width:320px; max-height:calc(100% - 160px); overflow:auto; padding:8px 10px; font-size:12px; }
    #wd-card h4 { margin:0 0 6px; display:flex; justify-content:space-between; align-items:center; padding:0; text-transform:none; letter-spacing:0; color:var(--ink); font-size:13px; }
    #wd-card h5 { margin:10px 0 4px; font-size:12px; border-top:1px solid var(--ovline); padding-top:8px; }
    #wd-card select, #wd-card input[type=password] { flex:1; min-width:0; font-size:12px; padding:3px 6px; }
    #wd-card .wd-legend { display:flex; gap:4px 10px; flex-wrap:wrap; margin:6px 0 2px; }
    #wd-card .wd-legend i, #wd-picked i { display:inline-block; width:10px; height:10px; border-radius:2px; margin-right:4px; vertical-align:-1px; }
    #wd-card .wd-bad { color:var(--warn); }
    #wd-card .wd-top { max-height:180px; overflow:auto; }
    /* The chosen cell or point: in a corner of the map, clear of the lines drawn from it. */
    #wd-picked { left:calc(var(--ovl, 0px) + 12px); top:10px; z-index:1150; max-width:min(420px, calc(100% - var(--ovl, 0px) - var(--ovr, 0px) - 24px)); max-height:60%; overflow:auto; padding:8px 30px 8px 10px; font-size:12px; line-height:1.45; }
    #wd-picked p { margin:4px 0; }
    #wd-picked .wd-close { position:absolute; right:4px; top:4px; border:0; background:transparent; color:var(--mute); font-size:14px; line-height:1; }
    #wd-picked table { border-collapse:collapse; margin:2px 0; }
    #wd-picked td { padding:1px 8px 1px 0; vertical-align:top; white-space:nowrap; }
    #wd-picked td.n { text-align:right; }
    #wd-picked button[data-wd] { margin-top:4px; font-size:12px; }
    .wd-line.leaflet-tooltip { background:var(--panel); color:var(--ink); border:1px solid var(--line); border-radius:6px; padding:2px 6px; font-size:11px; box-shadow:none; }
    .wd-line.leaflet-tooltip::before { display:none; }
  `;
  document.head.appendChild(style);

  const options = (all, list) => `<option value="">${all}</option>` + Object.entries(list).map(([k, v]) => `<option value="${k}">${v}</option>`).join("");
  const card = document.createElement("div");
  card.id = "wd-card"; card.className = "ov hidden";
  card.setAttribute("aria-label", "War driving");
  card.innerHTML = `
    <h4>War driving <button id="wd-x" style="border:0;background:transparent" title="Close" aria-label="Close">✕</button></h4>
    <label><input type="checkbox" id="wd-on"> <b>Show the war driving layer</b></label>
    <p class="hint">Where radios on the road have heard repeaters and anchors: open data (CC0) from the servers in the Servers list. Others see a point one hour after it is uploaded. The history bar does not change this layer.</p>
    <label>Placement <select id="wd-placement">${options("All placements", PLACEMENTS)}</select></label>
    <label>Antenna <select id="wd-antenna">${options("All antennas", ANTENNAS)}</select></label>
    <div class="wd-legend hint">
      <span><i style="background:${COLOURS.strong}"></i>Strong (SNR ≥ 0 dB)</span>
      <span><i style="background:${COLOURS.medium}"></i>Medium (≥ −10 dB)</span>
      <span><i style="background:${COLOURS.weak}"></i>Weak</span>
      <span><i style="background:${COLOURS.silent}"></i>Silent only</span>
    </div>
    <p class="hint" id="wd-note" role="status"></p>
    <div id="wd-errors" class="hint wd-bad"></div>
    <h5>Top list</h5>
    <div style="display:flex;gap:4px"><button class="chip" data-span="month" aria-pressed="true">This month</button><button class="chip" data-span="all" aria-pressed="false">All time</button></div>
    <div id="wd-top" class="wd-top"></div>
    <p class="hint">Ranked by the number of different 250 m cells with at least one heard point.</p>
    <h5>My own points</h5>
    <label>My war driving key <input type="password" id="wd-key" autocomplete="off" spellcheck="false" placeholder="Paste it here"></label>
    <label>Server <select id="wd-key-server"></select></label>
    <div style="display:flex;gap:4px;flex-wrap:wrap"><button id="wd-key-save" class="primary">Show my points</button><button id="wd-key-forget">Forget the key</button></div>
    <p class="hint">The key is kept in this browser only and sent only to the server chosen here. Whoever has it can see and delete your points: forget it on a shared computer.</p>
    <p class="hint" id="wd-mine" role="status"></p>`;
  $("mapwrap").appendChild(card);
  L.DomEvent.disableClickPropagation(card); L.DomEvent.disableScrollPropagation(card);

  const picked = document.createElement("div");
  picked.id = "wd-picked"; picked.className = "ov hidden";
  picked.setAttribute("aria-label", "War driving: the chosen place");
  picked.innerHTML = '<button type="button" class="wd-close" title="Close" aria-label="Close">✕</button><div class="wd-body" aria-live="polite"></div>';
  $("mapwrap").appendChild(picked);
  L.DomEvent.disableClickPropagation(picked); L.DomEvent.disableScrollPropagation(picked);
  const pickedBody = picked.querySelector(".wd-body");

  const layer = L.layerGroup();
  const active = () => S.real && S.on;
  const chipState = () => {
    for (const b of document.querySelectorAll('[data-act="wardriving"]')) b.setAttribute("aria-pressed", String(S.on));
    $("wd-on").checked = S.on;
  };

  async function get(server, path, key) {
    let r;
    try {
      r = await fetch(server + "/api/public/wardriving/" + path, { cache: "no-store", credentials: "omit", referrerPolicy: "no-referrer",
        redirect: key ? "error" : "follow", headers: key ? { Authorization: "Bearer " + key } : {}, signal: AbortSignal.timeout(10000) });
    } catch {
      throw Object.assign(new Error(location.protocol === "https:" && server.startsWith("http:") ? "cannot be read: this page is https and may only read https servers" : "could not be reached"), { status: 0 });
    }
    if (!r.ok) throw Object.assign(new Error(r.status === 404 ? "this server has no war driving" : r.status === 429 ? "asks to wait a little" : "answered " + r.status), { status: r.status });
    try { return await r.json(); } catch { throw Object.assign(new Error("answered something else"), { status: r.status }); }
  }

  // ---------- the public cells ----------
  // A node as the servers' public maps know it: the view's own reading first, then the Servers card's.
  const nodeOf = (a) => window.DKOverview?.state.nodes.get(a) || window.DKRealWorld?.nodes.get(a);
  const nodeName = (a) => nodeOf(a)?.name || a.slice(0, 8);
  const whereIs = (a) => { const n = nodeOf(a); return n && n.lat != null && n.lon != null ? { lat: n.lat, lon: n.lon } : null; };
  // The nodes heard in a place, one row each; those with a position also get a line on the map.
  function heardHtml(links) {
    if (!links.length) return "none";
    const rows = links.map((l) => `<tr><td><i style="background:${l.snr == null ? LINE_UNKNOWN : COLOURS[quality(l.snr)]}"></i>${esc(nodeName(l.node))} <span class="hint">${esc(l.node.slice(0, 8))}</span></td>
      <td class="n">${l.snr == null ? "" : esc(l.snr) + " dB"}</td><td class="n">${l.rssi == null ? "" : esc(l.rssi) + " dBm"}</td>
      <td class="n">${l.to ? esc(distanceText(l.metres) + " " + l.direction) : '<span class="hint">position not shared</span>'}</td></tr>
      ${l.snr_up == null ? "" : `<tr><td colspan="4" class="hint">It heard you ${esc(l.snr_up)} dB</td></tr>`}`).join("");
    return `<table>${rows}</table>${links.some((l) => l.to) ? '<button type="button" class="chip" data-wd="fit">Show the whole lines</button>' : ""}`;
  }
  function cellHtml(c, radius, links) {
    const heard = c.points - c.silent;
    return `<b><i style="background:${COLOURS[quality(c.snr)]}"></i>${c.snr == null ? "Silent only" : "Best SNR " + esc(c.snr) + " dB"}</b>
      <p>${esc(c.points)} point${c.points === 1 ? "" : "s"}${c.silent ? ` (${esc(c.silent)} silent, ${esc(heard)} heard)` : ""} · cell of ${radius >= 1000 ? radius / 1000 + " km" : radius + " m"}</p>
      <div><b>Repeaters heard</b> <span class="hint">best signal of each; distance from the middle of the cell</span><br>${heardHtml(links)}</div>
      <p><b>Equipment</b><br>${c.equipment.map((e) => `${esc(ANTENNAS[e.antenna] || e.antenna)} · ${esc(PLACEMENTS[e.placement] || e.placement)}: ${esc(e.points)}`).join("<br>") || "not said"}</p>
      <p>Last measured ${esc(c.last)}</p>`;
  }
  // ---------- the chosen cell or point ----------
  // A click is looked up here by its place. The shapes themselves take no clicks: the canvas they share with the rest
  // of the map may lie under another one, and the nodes keep their own clicks.
  function hit(point, latlng) {
    for (const [id, d] of S.dots) if (map.latLngToContainerPoint(d.getLatLng()).distanceTo(point) <= 8) return { dot: id };
    for (const [key, p] of S.cells) if (inside(latlng.lat, latlng.lng, p.wdRing)) return { cell: key };
    return null;
  }
  // What the chosen cell or point shows: its popup's text, the place the lines start and the links from there.
  function viewOf(what) {
    if (what.dot) {
      const d = S.dots.get(what.dot);
      if (!d) return null;
      const p = d.wdPoint, links = linksFrom(p, heardAt([...S.mine.values()].filter((x) => matches(x, S.placement, S.antenna)), p), whereIs);
      return { from: p, links, html: dotHtml(p, links) };
    }
    const cell = S.cells.get(what.cell)?.wdCell;
    if (!cell) return null;
    const links = linksFrom(cell, cell.heard, whereIs);
    return { from: cell, links, radius: S.radius, html: cellHtml(cell, S.radius, links) };
  }
  // The lines from the chosen place to the nodes heard there. They take no clicks.
  const lines = L.layerGroup();
  function drawLines(view) {
    lines.clearLayers();
    for (const l of view?.links || []) {
      if (!l.to) continue;
      const colour = l.snr == null ? LINE_UNKNOWN : COLOURS[quality(l.snr)], ends = [[view.from.lat, view.from.lon], [l.to.lat, l.to.lon]];
      L.polyline(ends, { color: "#0b1410", weight: 6, opacity: 0.55, interactive: false }).addTo(lines);
      L.polyline(ends, { color: colour, weight: 3, opacity: 1, interactive: false }).addTo(lines)
        .bindTooltip(esc(linkText(l, nodeName(l.node))), { permanent: true, direction: "center", className: "wd-line", opacity: 0.95 });
      L.circleMarker(ends[1], { radius: 11, color: colour, weight: 3, fill: false, interactive: false }).addTo(lines);
    }
    if (view && !map.hasLayer(lines)) lines.addTo(map);
  }
  function closePicked() {
    S.shown = S.view = null;
    picked.classList.add("hidden");
    drawLines(null);
  }
  // After a new reading the chosen one shows the new facts, or closes when its cell or point is gone. Cells of another
  // size are other cells: after a zoom the chosen one stays as it was read, so the lines can be followed to their end.
  function updatePicked() {
    if (!S.shown) return;
    const view = viewOf(S.shown);
    if (!view) {
      if (S.shown.cell && S.view?.radius !== S.radius) return;
      return closePicked();
    }
    if (S.shown.cell && view.radius !== S.view.radius) return;
    const changed = S.view.html !== view.html;
    S.view = view;
    if (changed) { pickedBody.innerHTML = view.html; drawLines(view); }
  }
  map.on("click", (e) => {
    if (!active()) return;
    const what = hit(e.containerPoint, e.latlng);
    closePicked();
    if (!what) return;
    const view = viewOf(what);
    S.shown = what; S.view = view;
    pickedBody.innerHTML = view.html;
    picked.classList.remove("hidden");
    picked.scrollTop = 0;
    drawLines(view);
  });
  picked.querySelector(".wd-close").onclick = closePicked;
  document.addEventListener("keydown", (e) => { if (e.key === "Escape" && S.shown) closePicked(); });
  // The whole of every line on the screen, beside the box (under it where the screen is narrow).
  picked.addEventListener("click", (e) => {
    if (!e.target.closest('[data-wd="fit"]') || !S.view) return;
    const ends = S.view.links.filter((l) => l.to).map((l) => [l.to.lat, l.to.lon]);
    const box = picked.getBoundingClientRect(), beside = box.width < map.getSize().x * 0.6;
    map.fitBounds(L.latLngBounds([[S.view.from.lat, S.view.from.lon], ...ends]),
      { paddingTopLeft: beside ? [box.width + 130, 60] : [30, box.height + 30], paddingBottomRight: [90, 60], maxZoom: 15 });
  });
  map.on("mousemove", (e) => { if (active()) map.getContainer().style.cursor = hit(e.containerPoint, e.latlng) ? "pointer" : ""; });

  function clearCells() {
    for (const p of S.cells.values()) layer.removeLayer(p);
    S.cells.clear();
    updatePicked();
  }
  // Cells are kept by their place and only changed where something is new.
  function drawCells(cells, radius) {
    if (radius !== S.radius) { S.radius = radius; clearCells(); }
    const seen = new Set();
    for (const c of cells) {
      seen.add(c.key);
      const colour = COLOURS[quality(c.snr)];
      let p = S.cells.get(c.key);
      if (!p) {
        const ring = corners(c.lat, c.lon, radius);
        p = L.polygon(ring, { color: colour, weight: 1, opacity: 0.9, fillColor: colour, fillOpacity: 0.45, interactive: false });
        p.wdRing = ring;
        S.cells.set(c.key, p);
        layer.addLayer(p);
        p.bringToBack();   // the nodes and links stay on top
      } else p.setStyle({ color: colour, fillColor: colour });
      p.wdCell = c;
    }
    for (const [key, p] of S.cells) if (!seen.has(key)) { layer.removeLayer(p); S.cells.delete(key); }
    updatePicked();
  }

  async function readCells() {
    if (!active()) return;
    const request = ++S.cellRequest, radius = radiusFor(map.getZoom()), b = map.getBounds(), servers = hosts();
    const query = `cells?bbox=${bboxOf(b.getSouth(), b.getWest(), b.getNorth(), b.getEast())}&radius=${radius}`
      + (S.placement ? "&placement=" + S.placement : "") + (S.antenna ? "&antenna=" + S.antenna : "");
    const lists = [], errors = [];
    await Promise.all(servers.map(async (s) => {
      try { lists.push(parseCells(await get(s, query))); } catch (e) { errors.push(`${s}: ${e.message}`); }
    }));
    if (request !== S.cellRequest || !active()) return;
    // When no server answered, what is on the map stays; its age is in the note.
    if (lists.length) {
      const cells = mergeCells(lists);
      drawCells(cells, radius);
      $("wd-note").textContent = (cells.length ? `${cells.length} cell${cells.length === 1 ? "" : "s"} in view` : "No war driving here yet")
        + ` · cells of ${radius >= 1000 ? radius / 1000 + " km" : radius + " m"} · updated ${new Date().toLocaleTimeString()}`;
    } else {
      if (radius !== S.radius) { closePicked(); clearCells(); }
      $("wd-note").textContent = "Nothing could be read.";
    }
    $("wd-errors").textContent = errors.join("; ");
  }

  // ---------- the top list ----------
  function drawTop() {
    $("wd-top").innerHTML = S.tops.map((t) => {
      const head = S.tops.length > 1 ? `<p class="hint">${esc(t.server)}</p>` : "";
      if (t.error) return head + `<p class="hint">${S.tops.length > 1 ? "" : esc(t.server) + ": "}${esc(t.error)}</p>`;
      const rows = Array.isArray(t.json[S.span]) ? t.json[S.span] : [];
      return head + (rows.length ? `<table>${rows.slice(0, 100).map((r, i) => `<tr><td class="n">${i + 1}</td><td>${esc(r.nickname)}</td><td class="n">${esc(+r.cells || 0)} cells</td></tr>`).join("")}</table>`
        : `<p class="hint">Nobody is on the top list yet.</p>`)
        + `<p class="hint">${esc(+t.json.contributors || 0)} contributors, ${esc(+t.json.points || 0)} points in all.</p>`;
    }).join("");
  }
  async function readTop() {
    if (!active()) return;
    const tops = await Promise.all(hosts().map(async (server) => {
      try { return { server, json: await get(server, "top") || {} }; } catch (e) { return { server, error: e.message }; }
    }));
    if (!active()) return;
    S.tops = tops; drawTop();
  }

  // ---------- my own points ----------
  const mineNote = (text, bad) => { $("wd-mine").textContent = text; $("wd-mine").classList.toggle("wd-bad", !!bad); };
  function clearDots() {
    for (const d of S.dots.values()) layer.removeLayer(d);
    S.dots.clear();
    updatePicked();
  }
  function dotHtml(p, links) {
    const e = p.equipment || {};
    return `<b><i style="background:${COLOURS[quality(p.kind === "silent" ? null : p.snr)]}"></i>My point</b>
      <p>${esc(new Date(+p.t).toLocaleString())}</p>
      ${links.length ? `<div><b>Heard here on this trip</b><br>${heardHtml(links)}</div>` : "<p>Silent: nothing was heard</p>"}
      <p>${esc(ANTENNAS[e.antenna] || e.antenna || "")} · ${esc(PLACEMENTS[e.placement] || e.placement || "")}</p>
      <p>${p.published ? "Visible to everyone" : "Not visible to others yet"}</p>`;
  }
  function drawDots() {
    const seen = new Set();
    let hidden = 0, waiting = 0;
    for (const p of S.mine.values()) {
      if (!matches(p, S.placement, S.antenna)) { hidden++; continue; }
      seen.add(p.id);
      if (!p.published) waiting++;
      // A white ring: not visible to others yet. A dark ring: published.
      const look = { color: p.published ? "#0b1410" : "#ffffff", fillColor: COLOURS[quality(p.kind === "silent" ? null : p.snr)] };
      let d = S.dots.get(p.id);
      if (!d) {
        d = L.circleMarker([p.lat, p.lon], { radius: 5, weight: 2, opacity: 1, fillOpacity: 1, interactive: false, ...look });
        S.dots.set(p.id, d);
        layer.addLayer(d);
      } else d.setStyle(look);
      d.wdPoint = p;
    }
    for (const [id, d] of S.dots) if (!seen.has(id)) { layer.removeLayer(d); S.dots.delete(id); }
    updatePicked();
    if (S.key) mineNote(S.mine.size ? `${seen.size} of your points on the map, ${waiting} of them not visible to others yet${hidden ? `; ${hidden} hidden by the filters` : ""} · updated ${new Date().toLocaleTimeString()}`
      : `The server has no points under this key yet · updated ${new Date().toLocaleTimeString()}`);
  }
  async function readMine() {
    const key = S.key, round = S.keyRound;
    if (!active() || !key || S.mineBusy || S.mineStopped) return;
    // The key goes only to the server it was entered for, and only while that server is in the list.
    if (!hosts().includes(key.server)) return mineNote(`The server of your key (${key.server}) is not in the Servers list, so the key is not sent.`, true);
    if (!mayHaveKey(key.server)) return mineNote("The key is only sent to an https server.", true);
    S.mineBusy = true;
    try {
      // Now and then everything is read again: points get published, and deleted ones disappear.
      const full = Date.now() - S.fullAt >= MINE_AGAIN;
      const into = full ? new Map() : new Map(S.mine);
      const started = Date.now();
      const since = await readPages((s) => get(key.server, "mine?since=" + s, key.key), full ? 0 : S.since, into);
      if (round !== S.keyRound || !active()) return;
      S.mine = into; S.since = since; if (full) S.fullAt = started;
      drawDots();
    } catch (e) {
      if (round !== S.keyRound) return;
      if (e.status === 401) { S.mineStopped = true; S.mine = new Map(); clearDots(); mineNote(`${key.server} does not know this key.`, true); }
      else if (e.status === 404) mineNote(`${key.server}: this server has no war driving, or cannot show your own points yet.`, true);
      else mineNote(`${key.server}: ${e.message}`, true);
    } finally {
      S.mineBusy = false;
      // The key was changed while this was being read: read again for the new one.
      if (round !== S.keyRound && S.key) setTimeout(readMine, 0);
    }
  }
  // Forget what was read with the earlier key.
  function newRound() {
    S.keyRound++; S.mine = new Map(); S.since = 0; S.fullAt = 0; S.mineStopped = false; clearDots(); mineNote("");
  }
  function serverOptions() {
    const list = hosts(), chosen = S.key?.server;
    const all = chosen && !list.includes(chosen) ? [...list, chosen] : list;
    $("wd-key-server").innerHTML = all.map((s) => `<option value="${esc(s)}">${esc(s)}</option>`).join("");
    $("wd-key-server").value = chosen || list[0];
    $("wd-key").placeholder = S.key ? "A key is saved in this browser" : "Paste it here";
    $("wd-key-forget").disabled = !S.key;
  }

  // ---------- on and off ----------
  function stop() {
    S.timers.forEach(clearInterval); S.timers = []; clearTimeout(S.moved);
    S.cellRequest++;
    closePicked(); map.getContainer().style.cursor = "";
    if (map.hasLayer(layer)) map.removeLayer(layer);
  }
  function start() {
    stop();
    if (!active()) { if (!S.on) $("wd-note").textContent = "The layer is off."; return; }
    layer.addTo(map);
    // Cells added while the layer was off the map are put behind the nodes again.
    for (const p of S.cells.values()) p.bringToBack();
    $("wd-note").textContent = "Fetching…";
    const quietly = (f) => () => { if (!document.hidden) f(); };
    S.timers = [setInterval(quietly(() => { readCells(); readTop(); }), CELLS_EVERY), setInterval(quietly(readMine), MINE_EVERY)];
    readCells(); readTop(); readMine();
  }
  function setOn(on) {
    S.on = !!on; save(ON_STORE, S.on); chipState(); start();
  }
  map.on("moveend", () => {
    if (!active()) return;
    clearTimeout(S.moved); S.moved = setTimeout(readCells, 500);
  });
  document.addEventListener("visibilitychange", () => { if (!document.hidden && active()) { readCells(); readMine(); } });
  window.addEventListener("dk-servers", () => { closePicked(); serverOptions(); clearCells(); S.tops = []; drawTop(); newRound(); if (active()) start(); });

  $("wd-x").onclick = () => card.classList.add("hidden");
  $("wd-on").onchange = (e) => setOn(e.target.checked);
  $("wd-placement").onchange = (e) => { S.placement = e.target.value; closePicked(); clearCells(); readCells(); drawDots(); };
  $("wd-antenna").onchange = (e) => { S.antenna = e.target.value; closePicked(); clearCells(); readCells(); drawDots(); };
  card.addEventListener("click", (e) => {
    const b = e.target.closest("[data-span]"); if (!b) return;
    S.span = b.dataset.span;
    for (const x of card.querySelectorAll("[data-span]")) x.setAttribute("aria-pressed", String(x === b));
    drawTop();
  });
  $("wd-key-save").onclick = () => {
    const typed = $("wd-key").value.trim().toLowerCase(), server = $("wd-key-server").value;
    if (!typed && !S.key) return mineNote("Paste your war driving key first.", true);
    if (typed && !/^[0-9a-f]{64}$/.test(typed)) return mineNote("A war driving key is 64 characters, the digits 0 to 9 and the letters a to f.", true);
    // A saved key is never moved to another server by choosing it: it has to be pasted again.
    if (!typed && server !== S.key.server) return mineNote("Paste the key again to use it with another server.", true);
    if (!mayHaveKey(server)) return mineNote("The key is only sent to an https server.", true);
    const stored = typed ? (S.key = { server, key: typed }, save(KEY_STORE, S.key)) : true;
    $("wd-key").value = "";
    newRound(); serverOptions();
    if (!S.on) setOn(true); else readMine();
    if (!stored) mineNote("This browser cannot keep the key: it is forgotten when the page is closed.", true);
    else if (!$("wd-mine").textContent) mineNote("Fetching your points…");
  };
  $("wd-key-forget").onclick = () => {
    S.key = null; save(KEY_STORE, null); $("wd-key").value = "";
    newRound(); serverOptions(); mineNote("The key is forgotten.");
  };
  serverOptions(); chipState();

  // The Real network view starts and stops the layer, and opens the card.
  window.DKWarDriving = {
    setReal: (real) => { S.real = !!real; if (!real) card.classList.add("hidden"); serverOptions(); chipState(); start(); },
    // The chip: opens the card with the layer on; with the card open, closes it.
    toggleCard: () => {
      const opening = card.classList.contains("hidden");
      if (opening) serverOptions();
      card.classList.toggle("hidden", !opening);
      if (opening && !S.on) setOn(true);
    },
    show: () => { serverOptions(); card.classList.remove("hidden"); if (!S.on) setOn(true); },
    state: S, rules: pure, refresh: () => { readCells(); readTop(); readMine(); },
  };
})();
