// Satellite links and APRS in the Denmark simulator (page side).
// The engine part is maarse-sim-wasm/src/sat.rs and aprs_sim.rs, which run the
// real maarse_hostrules::satlink and ::aprs code. This file only shows and
// edits: the satellite link on the map with its pass window, the card in
// Build, the numbers in Results, the APRS stations layer and the APRS log.
(function () {
  "use strict";
  const dk = window.DKSim, DK = window.DkScenarios;
  if (!dk || !dk.map || !DK) return;
  const map = dk.map;
  const $ = (id) => document.getElementById(id);
  const esc = (t) => String(t ?? "").replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
  const mmss = (s) => { s = Math.max(0, Math.round(s)); const h = Math.floor(s / 3600), m = Math.floor(s % 3600 / 60), r = s % 60; return (h ? h + ":" + String(m).padStart(2, "0") : m) + ":" + String(r).padStart(2, "0"); };
  const sc = () => dk.scenario || { nodes: [], links: [] };
  const sim = () => dk.sim;

  let sat = null, aprs = null, modem = "trillium";
  let logLines = [], logSince = 0, logFilter = "all";
  const PRECISIONS = [["off", "Off (never leaves the node)"], ["km10", "10 km"], ["km1", "1 km"], ["precise", "Precise (1 m)"]];
  const hasSat = () => (sc().links || []).some((l) => l.kind === "sat");
  const gateways = () => (sc().nodes || []).map((n, i) => [n, i]).filter(([n]) => n.aprs);

  // ---------- map: satellite link style, label and pass strip ----------
  const satLayer = L.layerGroup().addTo(map);
  const aprsLayer = L.layerGroup().addTo(map);
  let satLabels = new Map();
  const satState = (k) => sat && sat.links.find((c) => c.link === k);

  function linkView(k, l, ok, a, b) {
    const c = satState(k);
    const open = c ? c.open : false;
    const dark = (document.documentElement.dataset.theme || (matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light")) === "dark";
    const col = dark ? "#fbbf24" : "#b45309";
    const style = { color: col, weight: open && ok ? 3.5 : 2, opacity: ok ? (open ? 0.95 : 0.55) : 0.25, dashArray: !ok ? "2 7" : open ? null : "1 8", lineCap: "round" };
    const tip = `${esc(l.label || "Satellite link")} (${esc((l.sat && l.sat.modem) || "satellite")}): ${a} to ${b}.<br>${!ok ? "link down" : open ? "a satellite is overhead now" : "no satellite in view"}${c ? ` · ${c.up_dir.queued + c.down_dir.queued} waiting · ${c.up_dir.sent + c.down_dir.sent} sent · ${c.lost} lost` : ""}<br><span class="tip-hint">click: ${ok ? "cut" : "restore"} · right-click: more</span>`;
    return { style, tip };
  }

  function drawSatLabels() {
    satLayer.clearLayers(); satLabels = new Map();
    if (!$("ly-sat") || !$("ly-sat").checked) return;
    (sc().links || []).forEach((l, k) => {
      if (l.kind !== "sat") return;
      const a = sc().nodes[l.a], b = sc().nodes[l.b];
      if (!a || !b) return;
      const mk = L.marker([(a.lat + b.lat) / 2, (a.lon + b.lon) / 2], { interactive: false, icon: L.divIcon({ className: "sa-pass", html: '<span class="sa-chip">…</span>', iconSize: [0, 0] }) }).addTo(satLayer);
      satLabels.set(k, mk);
    });
    updateSatLabels();
  }
  function chipText(c) {
    if (!c.up) return ["down", "link down"];
    const q = c.up_dir.queued + c.down_dir.queued;
    if (c.open) return ["open", `pass open · ${mmss(c.change_in_s)} left${q ? ` · ${q} waiting` : ""}`];
    return ["closed", `next pass in ${mmss(c.change_in_s)}${q ? ` · ${q} waiting` : ""}`];
  }
  function updateSatLabels() {
    if (!sat) return;
    for (const [k, mk] of satLabels) {
      const c = satState(k);
      const el = mk.getElement && mk.getElement();
      if (!c || !el) continue;
      const [cls, text] = chipText(c);
      const chip = el.querySelector(".sa-chip");
      if (chip) { chip.className = "sa-chip " + cls; chip.textContent = text; }
    }
  }

  // The next hours as a strip: windows when a satellite is overhead, the clock.
  function passStrip(c, nowS) {
    const W = 300, H = 16, span = 6 * 3600, t0 = Math.max(0, nowS - 3600);
    const x = (t) => ((t - t0) / span * W).toFixed(1);
    let r = "";
    const first = Math.max(0, Math.floor((t0 - c.offset_s - c.length_s) / c.period_s));
    for (let k = first; ; k++) {
      const s0 = c.offset_s + k * c.period_s;
      if (s0 > t0 + span) break;
      r += `<rect x="${x(s0)}" y="2" width="${Math.max(1.5, c.length_s / span * W).toFixed(1)}" height="${H - 4}" rx="2" class="sa-win"/>`;
    }
    return `<svg class="sa-strip" viewBox="0 0 ${W} ${H}" preserveAspectRatio="none" role="img" aria-label="Pass windows for the next six hours"><rect x="0" y="0" width="${W}" height="${H}" rx="3" class="sa-rail"/>${r}<line x1="${x(nowS)}" x2="${x(nowS)}" y1="0" y2="${H}" class="sa-now"/></svg>`;
  }

  // ---------- APRS on the map ----------
  function symbolOf(sym) { return sym && sym[1] === ">" ? "car" : sym && sym[1] === "_" ? "wx" : sym && sym[1] === "[" ? "man" : "home"; }
  function drawAprs() {
    aprsLayer.clearLayers();
    if (!aprs || !aprs.on || !$("ly-aprs") || !$("ly-aprs").checked) return;
    const now = aprs.t;
    for (const g of aprs.gateways) {
      const n = sc().nodes[g.node]; if (!n) continue;
      L.circleMarker([n.lat, n.lon], { radius: 11, color: "#a855f7", weight: 2, fill: false, interactive: false }).addTo(aprsLayer);
      if (g.rf) L.circle([n.lat, n.lon], { radius: g.rf_range_km * 1000, color: "#f59e0b", weight: 1, dashArray: "4 6", fill: false, interactive: false }).addTo(aprsLayer);
    }
    for (const o of aprs.objects) {
      L.marker([o.lat, o.lon], { icon: L.divIcon({ className: "sa-icon", html: '<span class="sa-obj" title="Må:rse object">M</span>', iconSize: [16, 16] }) })
        .bindPopup(`<b>${esc(o.name)}</b> <span class="sa-tag obj">Må:rse object</span><br>${esc(o.comment)}<br>${o.reports} report(s), last ${mmss((now - o.t) / 1000)} ago<br><code class="sa-raw">${esc(o.line)}</code>`)
        .addTo(aprsLayer);
    }
    for (const s of aprs.stations) {
      const kind = symbolOf(s.symbol);
      L.marker([s.lat, s.lon], { icon: L.divIcon({ className: "sa-icon", html: `<span class="sa-sta ${s.rf_only ? "rf" : "is"}"><i class="${kind}"></i></span><span class="sa-call">${esc(s.call)}</span>`, iconSize: [16, 16], iconAnchor: [8, 8] }) })
        .bindPopup(`<b>${esc(s.call)}</b> <span class="sa-tag ${s.rf_only ? "rf" : "is"}">${s.rf_only ? "VHF only" : "APRS-IS"}</span><br>${esc(s.comment)}<br>${s.last_t ? "last packet " + mmss((now - s.last_t) / 1000) + " ago" : "no packet yet"}${s.rf_only ? (s.heard_by_rf ? " · heard by a TNC" : " · not heard by any TNC") : ""}<br><code class="sa-raw">${esc(s.last_line || "—")}</code>`)
        .addTo(aprsLayer);
    }
  }

  // ---------- polling ----------
  let lastEng = null, lastOpen = "";
  function poll() {
    const e = sim();
    if (!e) return;
    if (e !== lastEng) { lastEng = e; sat = null; aprs = null; logLines = []; logSince = 0; lastOpen = ""; }
    if (hasSat()) {
      try { sat = e.call({ cmd: "sat" }); } catch (x) { sat = null; }
      const sig = sat ? sat.links.map((c) => (c.open ? 1 : 0) + "" + (c.up ? 1 : 0)).join("") : "";
      if (sig !== lastOpen) { lastOpen = sig; dk.redrawLinks(); }
      updateSatLabels();
    } else sat = null;
    if (gateways().length) {
      try {
        aprs = e.call({ cmd: "aprs" });
        const r = e.call({ cmd: "aprs_log", since: logSince, max: 400 });
        if (r.lines.length) { logLines.push(...r.lines); if (logLines.length > 1500) logLines.splice(0, logLines.length - 1500); logSince = r.lines[r.lines.length - 1].i; renderLog(); }
      } catch (x) { aprs = null; }
      drawAprs();
    } else aprs = null;
    renderDock(); renderStats();
  }

  // ---------- the dock card: passes and counters ----------
  const dock = $("dock");
  const card = document.createElement("section");
  card.id = "sa-dock"; card.className = "ov hidden"; card.setAttribute("aria-label", "Satellite and APRS");
  const logw = document.createElement("section");
  logw.id = "sa-log"; logw.className = "ov hidden"; logw.setAttribute("aria-label", "APRS log");
  function dockOn() { document.body.classList.toggle("dock-on", [...dock.children].some((c) => !c.classList.contains("hidden"))); }
  if (dock) {
    dock.appendChild(card); dock.appendChild(logw);
    for (const el of [card, logw]) new MutationObserver(dockOn).observe(el, { attributes: true, attributeFilter: ["class"] });
    L.DomEvent.disableClickPropagation(card); L.DomEvent.disableClickPropagation(logw);
  }
  let cardShown = true;
  function renderDock() {
    const show = (sat && sat.links.length) || (aprs && aprs.on);
    card.classList.toggle("hidden", !show || !cardShown);
    if (!show || !cardShown) return;
    const nowS = (sat ? sat.t : aprs.t) / 1000;
    // The frame (title, close, the log button) is rebuilt only when it changes,
    // so a press on a button is never lost to a redraw; the numbers refresh in #sa-live.
    const frame = JSON.stringify([!!(aprs && aprs.on), logw.classList.contains("hidden")]);
    if (card.dataset.frame !== frame) {
      card.dataset.frame = frame;
      card.innerHTML = `<div class="dock-head"><span>Satellite and APRS</span><button class="icon" id="sa-dock-x" aria-label="Close" title="Close">×</button></div><div id="sa-live"></div>` +
        (aprs && aprs.on ? `<div class="row sa-foot"><button id="sa-open-log">${logw.classList.contains("hidden") ? "Open the APRS log" : "Close the APRS log"}</button></div>` : "");
      $("sa-dock-x").onclick = () => { cardShown = false; renderDock(); };
      const b = $("sa-open-log"); if (b) b.onclick = () => toggleLog();
    }
    let h = "";
    for (const c of sat ? sat.links : []) {
      const [cls, text] = chipText(c);
      h += `<div class="sa-sec"><div class="sa-row"><b>${esc(c.label)}</b><span class="sa-chip ${cls}">${esc(text)}</span></div>
        ${passStrip(c, nowS)}
        <div class="sa-nums"><span title="packets waiting in the outbox (up: terminal to ground, down: ground to terminal)">waiting ${c.up_dir.queued} ↑ ${c.down_dir.queued} ↓</span><span>sent ${c.up_dir.sent} ↑ ${c.down_dir.sent} ↓</span><span>lost ${c.lost}</span><span title="messages used in the current budget window">budget ${c.up_dir.budget_used}/${c.budget} ↑ ${c.down_dir.budget_used}/${c.budget} ↓</span></div></div>`;
    }
    for (const g of aprs ? aprs.gateways : []) {
      h += `<div class="sa-sec"><div class="sa-row"><b>APRS gateway ${esc(g.call)}</b><span class="sa-chip open">${g.rf ? "APRS-IS + VHF" : "APRS-IS"}</span></div>
        <div class="sa-nums"><span>positions out ${g.positions_out}</span><span>messages in ${g.msgs_in}</span><span>acks out ${g.acks_out}</span><span>text out ${g.msgs_out}</span><span>acks in ${g.acks_in}</span>${g.rf ? `<span>VHF heard ${g.rf_in}</span>` : ""}</div></div>`;
    }
    const live = $("sa-live");
    if (live) live.innerHTML = h;
  }

  // ---------- the APRS log window ----------
  const DIRS = { "is-in": ["IS in", "in"], "is-out": ["IS out", "out"], "rf-in": ["VHF in", "in"], "rf-out": ["VHF out", "out"], "rf-miss": ["VHF lost", "miss"] };
  function toggleLog(force) {
    const open = force === undefined ? logw.classList.contains("hidden") : force;
    logw.classList.toggle("hidden", !open);
    if (open) buildLog();
    card.dataset.frame = "";
    renderDock();
  }
  function buildLog() {
    const stations = aprs ? aprs.stations : [];
    const users = (sc().nodes || []).map((n, i) => [n, i]).filter(([n]) => !n.aprs && (n.kind === "handheld" || n.kind === "relay" || n.kind === "mobile")).slice(0, 40);
    logw.innerHTML = `<div class="dock-head"><span>APRS log: raw TNC2 lines</span><button class="icon" id="sa-log-x" aria-label="Close" title="Close">×</button></div>
      <div class="row"><select id="sa-lf" aria-label="Show"><option value="all">All lines</option><option value="in">Heard</option><option value="out">Sent</option><option value="is">APRS-IS only</option><option value="rf">VHF only</option><option value="obj">Må:rse objects</option><option value="msg">Messages and acks</option></select><button id="sa-lclear">Clear</button></div>
      <div id="sa-lines" class="sa-lines mono" tabindex="0" aria-label="APRS lines"></div>
      <details class="sa-try"><summary>Try it</summary>
        <label>APRS station <select id="sa-s-call">${stations.map((s) => `<option>${esc(s.call)}</option>`).join("")}</select></label>
        <label>writes to the gateway <input id="sa-s-text" size="22" value="Hello from APRS" maxlength="67"> <button id="sa-s-go">Send</button></label>
        <label>Må:rse user <select id="sa-c-node">${users.map(([n, i]) => `<option value="${i}">${esc(dk.name(i))}</option>`).join("")}</select></label>
        <label>writes on the channel <input id="sa-c-text" size="22" value="@${esc(stations[0] ? stations[0].call : "OZ9XYZ-7")} Hello from the mesh" maxlength="90"> <button id="sa-c-go">Send</button></label>
        <p class="hint">Text that starts with @CALLSIGN leaves for APRS; any other channel text stays on the mesh. Press play: nothing moves while the clock is stopped.</p></details>`;
    $("sa-log-x").onclick = () => toggleLog(false);
    $("sa-lf").value = logFilter;
    $("sa-lf").onchange = (e) => { logFilter = e.target.value; renderLog(); };
    $("sa-lclear").onclick = () => { logLines = []; renderLog(); };
    $("sa-s-go").onclick = () => { try { sim().call({ cmd: "aprs_say", call: $("sa-s-call").value, to: "", text: $("sa-s-text").value }); sim().step(50); poll(); } catch (e) { /* no station */ } };
    $("sa-c-go").onclick = () => { try { sim().call({ cmd: "aprs_chat", node: +$("sa-c-node").value, gateway: 0, text: $("sa-c-text").value }); sim().step(50); poll(); } catch (e) { /* no node */ } };
    renderLog();
  }
  const keep = (l) => logFilter === "all" || (logFilter === "in" && l.dir.endsWith("-in")) || (logFilter === "out" && l.dir.endsWith("-out")) || (logFilter === "is" && l.dir.startsWith("is")) || (logFilter === "rf" && l.dir.startsWith("rf"))
    || (logFilter === "obj" && l.line.includes(":;M")) || (logFilter === "msg" && /::\S+\s*:/.test(l.line));
  function renderLog() {
    const box = $("sa-lines");
    if (!box || logw.classList.contains("hidden")) return;
    const stick = box.scrollTop + box.clientHeight >= box.scrollHeight - 30;
    box.innerHTML = logLines.filter(keep).slice(-300).map((l) => { const [t, c] = DIRS[l.dir] || [l.dir, "in"]; return `<div class="sa-l ${c}" title="${esc(l.note)}"><span class="sa-t">${mmss(l.t / 1000)}</span><span class="sa-d">${t}</span><span class="sa-x">${esc(l.line)}</span>${l.note ? `<span class="sa-n">${esc(l.note)}</span>` : ""}</div>`; }).join("") || '<div class="hint">No lines yet. Press play.</div>';
    if (stick) box.scrollTop = box.scrollHeight;
  }

  // ---------- results ----------
  function renderStats() {
    const box = $("sa-stats");
    if (!box) return;
    if (!(sat && sat.links.length) && !(aprs && aprs.on)) { if (box.innerHTML) box.innerHTML = ""; return; }
    let h = "";
    for (const c of sat ? sat.links : []) {
      const row = (d, name) => `<tr><td>${name}</td><td class="n">${d.queued}</td><td class="n">${d.sent}</td><td class="n">${d.delivered}</td><td class="n">${d.budget_used}/${c.budget}</td><td class="n">${d.delivered ? d.delay_avg_s.toFixed(0) + " s" : "–"}</td><td class="n">${d.delivered ? d.delay_max_s.toFixed(0) + " s" : "–"}</td></tr>`;
      const off = (d) => Object.entries(d.kept_off_by).map(([k, v]) => `${v} ${k}`).join(", ") || "none";
      h += `<h4>${esc(c.label)}: satellite</h4><div class="scroll"><table><tr><th></th><th>queued</th><th>sent</th><th>arrived</th><th>budget</th><th>delay avg</th><th>max</th></tr>${row(c.up_dir, "terminal → ground")}${row(c.down_dir, "ground → terminal")}</table></div>
        <p class="hint">Lost in the sky: ${c.lost}. Duplicates not queued again: ${c.up_dir.duplicates + c.down_dir.duplicates}. Kept off the link (floods, bulk, files): ${off(c.up_dir)} up; ${off(c.down_dir)} down. Pass ${Math.round(c.length_s / 60)} min every ${Math.round(c.period_s / 60)} min, up to ${c.max_up} / ${c.max_down} bytes a message, ${c.latency_s} s latency.</p>`;
    }
    for (const g of aprs ? aprs.gateways : []) {
      h += `<h4>APRS gateway ${esc(g.call)}</h4><div class="kpi"><div><b>${g.positions_out}</b><span>object reports out</span></div><div><b>${g.msgs_in}</b><span>messages in (acked ${g.acks_out})</span></div><div><b>${g.msgs_out}</b><span>messages out (acked ${g.acks_in})</span></div></div>
        <p class="hint">Held back for privacy: ${g.blocked.length} node(s). Not for this gateway: ${g.not_for_us}. The cloud holds ${aprs.objects.length} Må:rse object(s).</p>`;
    }
    if (box.dataset.h !== h) { box.dataset.h = h; box.innerHTML = h; }
  }

  // ---------- the Build card ----------
  const MODEM_LIST = Object.entries(DK.SAT_MODEMS);
  const num = (v, d) => (isFinite(+v) && v !== "" ? +v : d);
  function buildCard() {
    const body = $("sa-body");
    if (!body) return;
    const links = (sc().links || []).map((l, k) => [l, k]).filter(([l]) => l.kind === "sat");
    let h = `<h4>Satellite links</h4><p class="hint">A satellite link joins a terminal (a host on an island or in a blackout, no internet) and a ground station (a host with internet). It is a slow message link, not a radio link and not backbone: it carries direct messages, acks, alerts and path or key requests for the other end, and keeps floods, files and public channel chat off. Messages wait for a pass; each one counts against a budget.</p>
      <label>New links use <select id="sa-modem">${MODEM_LIST.map(([k, m]) => `<option value="${k}" ${k === modem ? "selected" : ""}>${esc(m.name)}</option>`).join("")}</select></label>
      <div class="row"><button data-tool="sat-terminal" id="sa-add-term">+ Satellite terminal (place, then click the ground station)</button><button data-tool="link-sat" id="sa-add-link">Link: Satellite (two clicks)</button></div>`;
    for (const [l, k] of links) {
      const s = l.sat || {};
      h += `<div class="sa-edit" data-k="${k}"><b>${esc(l.label || "Satellite link")}</b> <span class="hint">${esc(dk.name(l.a))} → ${esc(dk.name(l.b))}</span>
        <div class="sa-grid">
          <label>Modem <select data-f="preset"><option value="">custom</option>${MODEM_LIST.map(([id, m]) => `<option value="${id}" ${m.name === s.modem ? "selected" : ""}>${esc(m.name)}</option>`).join("")}</select></label>
          <label>Largest message up <input data-f="max_up" type="number" min="10" max="2000" value="${s.max_up}"> B</label>
          <label>Largest message down <input data-f="max_down" type="number" min="10" max="2000" value="${s.max_down}"> B</label>
          <label>A pass every <input data-f="period_s" type="number" min="1" step="1" value="${+(s.period_s / 60).toFixed(2)}"> min</label>
          <label>Pass length <input data-f="length_s" type="number" min="0" step="0.5" value="${+(s.length_s / 60).toFixed(2)}"> min</label>
          <label>First pass at <input data-f="offset_s" type="number" min="0" step="1" value="${+(s.offset_s / 60).toFixed(2)}"> min</label>
          <label>Latency <input data-f="latency_s" type="number" min="0" step="5" value="${s.latency_s}"> s</label>
          <label>Lost <input data-f="loss_percent" type="number" min="0" max="100" value="${s.loss_percent}"> %</label>
          <label>Budget <input data-f="budget" type="number" min="0" value="${s.budget}"> messages per <input data-f="budget_window_s" type="number" min="0.1" step="0.5" value="${+(s.budget_window_s / 3600).toFixed(2)}"> h (each end)</label>
        </div>
        <div class="row"><button data-act="apply">Apply (restarts)</button><button data-act="del" class="danger">Delete link</button></div></div>`;
    }
    h += `<h4>APRS</h4><p class="hint">Switch on a gateway at a host (right-click a host, or here). Må:rse positions go out as APRS objects from the gateway's callsign, at most one per node every 10 minutes; a node that shares nothing (Off) never leaves, and nothing finer than the gateway's limit leaves. Messages to the gateway's callsign appear in the chosen Må:rse channel and are acknowledged; channel text that starts with @CALLSIGN goes out. Fake stations beacon in a simulated APRS-IS cloud and, with a TNC, on VHF.</p>`;
    const gws = gateways();
    const hosts = (sc().nodes || []).map((n, i) => [n, i]).filter(([n]) => n.kind === "host" && !n.aprs);
    h += `<div class="row"><label>Gateway on <select id="sa-gw-host">${hosts.map(([n, i]) => `<option value="${i}">${esc(dk.name(i))}</option>`).join("") || "<option value=''>(no host without a gateway)</option>"}</select></label> <button id="sa-gw-add" ${hosts.length ? "" : "disabled"}>Switch on</button></div>`;
    for (const [n, i] of gws) {
      const a = n.aprs;
      h += `<div class="sa-edit" data-n="${i}"><b>${esc(dk.name(i))}</b>
        <div class="sa-grid">
          <label>Callsign <input data-g="call" size="10" value="${esc(a.call || "OZ1MRS-10")}"></label>
          <label>Mesh channel <select data-g="channel"><option value="public" ${a.channel !== "aprs" ? "selected" : ""}>public</option><option value="aprs" ${a.channel === "aprs" ? "selected" : ""}>aprs (own channel)</option></select></label>
          <label>Finest position sent <select data-g="finest">${[["km10", "10 km"], ["km1", "1 km"], ["precise", "precise"]].map(([v, t]) => `<option value="${v}" ${(a.finest || "km1") === v ? "selected" : ""}>${t}</option>`).join("")}</select></label>
          <label>One report per node every <input data-g="min_interval_s" type="number" min="1" value="${a.min_interval_s || 600}"> s</label>
          <label><input data-g="rf" type="checkbox" ${a.rf ? "checked" : ""}> KISS TNC with VHF radio</label>
          <label>VHF range <input data-g="rf_range_km" type="number" min="1" value="${a.rf_range_km || 40}"> km</label>
        </div>
        <div class="row"><button data-act="gw-apply">Apply (restarts)</button><button data-act="gw-off" class="danger">Switch off</button></div></div>`;
    }
    h += `<h4>Who shares a position</h4><p class="hint">Only the gateway looks at this. Every node starts at Off. You can also set one node in the inspector.</p>
      <div class="row"><label>Set all <select id="sa-prec-kind"><option value="handheld">handhelds</option><option value="all">every node</option><option value="host">hosts</option></select> to <select id="sa-prec">${PRECISIONS.map(([v, t]) => `<option value="${v}">${t}</option>`).join("")}</select></label> <button id="sa-prec-go">Apply (restarts)</button></div>`;
    body.innerHTML = h;
    $("sa-modem").onchange = (e) => { modem = e.target.value; };
    body.querySelectorAll("#sa-add-term,#sa-add-link").forEach((b) => b.onclick = () => dk.setTool(b.dataset.tool));
    body.querySelectorAll(".sa-edit[data-k]").forEach((box) => {
      const k = +box.dataset.k, l = sc().links[k];
      box.querySelector('[data-f="preset"]').onchange = (e) => {
        const m = DK.SAT_MODEMS[e.target.value]; if (!m) return;
        l.sat = Object.assign({}, m, { modem: m.name }); dk.edited(); buildCard();
      };
      box.querySelector('[data-act="apply"]').onclick = () => {
        const g = (f) => box.querySelector(`[data-f="${f}"]`).value;
        l.sat = Object.assign({}, l.sat, { max_up: num(g("max_up"), 100), max_down: num(g("max_down"), 100), period_s: Math.max(1, num(g("period_s"), 90) * 60), length_s: Math.max(0, num(g("length_s"), 10) * 60), offset_s: Math.max(0, num(g("offset_s"), 0) * 60),
          latency_s: num(g("latency_s"), 30), loss_percent: Math.min(100, num(g("loss_percent"), 5)), budget: num(g("budget"), 48), budget_window_s: Math.max(60, num(g("budget_window_s"), 24) * 3600) });
        const m = Object.values(DK.SAT_MODEMS).find((x) => x.name === l.sat.modem);
        if (m && ["max_up", "max_down", "period_s", "length_s", "latency_s", "loss_percent", "budget"].some((f) => m[f] !== l.sat[f])) l.sat.modem = "Custom modem";
        dk.edited(); buildCard();
      };
      box.querySelector('[data-act="del"]').onclick = () => { sc().links.splice(k, 1); dk.edited(); buildCard(); };
    });
    const add = $("sa-gw-add");
    if (add) add.onclick = () => { const i = +$("sa-gw-host").value; const n = sc().nodes[i]; if (!n) return; n.aprs = { call: "OZ1MRS-10", channel: "public", finest: "km1", min_interval_s: 600, rf: false, rf_range_km: 40 }; if (!n.precision) n.precision = "km1"; dk.edited(); buildCard(); };
    body.querySelectorAll(".sa-edit[data-n]").forEach((box) => {
      const n = sc().nodes[+box.dataset.n];
      box.querySelector('[data-act="gw-apply"]').onclick = () => {
        const g = (f) => box.querySelector(`[data-g="${f}"]`);
        n.aprs = { call: g("call").value.trim().toUpperCase() || "OZ1MRS-10", channel: g("channel").value, finest: g("finest").value, min_interval_s: num(g("min_interval_s").value, 600), rf: g("rf").checked, rf_range_km: num(g("rf_range_km").value, 40) };
        dk.edited(); buildCard();
      };
      box.querySelector('[data-act="gw-off"]').onclick = () => { delete n.aprs; dk.edited(); buildCard(); };
    });
    $("sa-prec-go").onclick = () => {
      const kind = $("sa-prec-kind").value, v = $("sa-prec").value;
      for (const n of sc().nodes) if (kind === "all" || n.kind === kind) n.precision = v;
      dk.edited(); buildCard();
    };
  }

  // ---------- hooks used by app.js ----------
  window.DKSat = {
    linkView,
    newLink(a, b) {
      const na = dk.name(a), nb = dk.name(b);
      const l = DK.satLink(a, b, modem, { label: `Satellite link ${na} - ${nb}` });
      const n = sc().nodes[b]; if (n && n.kind === "host" && n.internet === false) n.internet = true;
      return l;
    },
    nodeItems(i) {
      const n = sc().nodes[i], items = [];
      if (n.kind === "host") {
        items.push({ label: "Satellite link from here (this is the terminal)…", run: () => dk.setTool("link-sat", i) });
        items.push(n.aprs ? { label: "Switch off the APRS gateway", run: () => { delete n.aprs; dk.edited(); } }
          : { label: "Switch on an APRS gateway here", run: () => { n.aprs = { call: "OZ1MRS-10", channel: "public", finest: "km1", min_interval_s: 600, rf: false, rf_range_km: 40 }; if (!n.precision) n.precision = "km1"; dk.edited(); } });
      }
      if (gateways().length) for (const [v, t] of PRECISIONS) items.push({ label: `Share position with APRS: ${t}${(n.precision || "off") === v ? " ✓" : ""}`, run: () => { n.precision = v; dk.edited(); } });
      return items;
    },
    inspectorHtml(i, n) {
      const sl = (sc().links || []).map((l, k) => [l, k]).filter(([l]) => l.kind === "sat" && (l.a === i || l.b === i));
      return `<h3>Satellite and APRS</h3>
        <label>Position shared with APRS <select id="sa-in-prec">${PRECISIONS.map(([v, t]) => `<option value="${v}" ${(n.precision || "off") === v ? "selected" : ""}>${t}</option>`).join("")}</select></label>
        ${n.aprs ? `<p class="hint">APRS gateway ${esc(n.aprs.call)} on the ${esc(n.aprs.channel)} channel${n.aprs.rf ? ", with a TNC on VHF" : ""}.</p>` : ""}
        ${sl.map(([l]) => `<p class="hint">${l.a === i ? "Satellite terminal" : "Ground station"} of ${esc(l.label || "a satellite link")}.</p>`).join("")}`;
    },
    inspectorBind(box, i, n) {
      const s = box && box.querySelector("#sa-in-prec");
      if (s) s.onchange = () => { n.precision = s.value; dk.edited(); };
    },
    rebuilt() { lastEng = null; buildCard(); drawSatLabels(); logw.classList.add("hidden"); card.dataset.frame = ""; cardShown = true; poll(); },
  };

  // ---------- layers and legend ----------
  const layers = $("layers");
  if (layers) {
    const anchor = $("ly-paths") ? $("ly-paths").closest("label") : null;
    const mk = (id, text, on) => { const l = document.createElement("label"); l.innerHTML = `<input type="checkbox" id="${id}" ${on ? "checked" : ""}> ${text}`; return l; };
    const a = mk("ly-sat", "Satellite links and passes", true), b = mk("ly-aprs", "APRS stations and objects", true);
    if (anchor) { anchor.after(a); a.after(b); } else { layers.appendChild(a); layers.appendChild(b); }
    $("ly-sat").onchange = (e) => { if (e.target.checked) satLayer.addTo(map); else map.removeLayer(satLayer); drawSatLabels(); };
    $("ly-aprs").onchange = () => drawAprs();
  }
  const lg = $("legend-body");
  if (lg) {
    const add = () => {
      if (lg.querySelector("#sa-legend")) return;
      const d = document.createElement("div"); d.id = "sa-legend";
      d.innerHTML = '<div class="sub">Satellite and APRS</div><div><i class="sa-lg-sat"></i>satellite link (solid: pass open)</div><div><i class="sa-lg is"></i>APRS-IS station</div><div><i class="sa-lg rf"></i>VHF-only station</div><div><i class="sa-lg obj"></i>Må:rse object on APRS</div>';
      lg.appendChild(d);
    };
    new MutationObserver(add).observe(lg, { childList: true });
    add();
  }
  setInterval(poll, 500);
    buildCard(); drawSatLabels();
})();
