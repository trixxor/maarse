// The Android app as a web page, for the Denmark simulator's phones.
//
// A replica of the Compose screens in android/app/src/main/java/dk/maarse/app/ui
// (Shell.kt: five places Chats, Pages, Nodes, Network, Settings; Chats.kt,
// Nodes.kt, Network.kt, Settings.kt, Account.kt, PagesScreen.kt, CallScreen.kt,
// AnnouncesScreen.kt) with the same wording, and the node logic of Node.kt,
// Pages.kt and Calls.kt: the same companion commands, sent in the same order.
//
// Transport: the parent page (phone.js) hands our command frames to the engine
// (phone_cmd) and posts the node's event frames back ({simFrames, simAlive}).
// URL: ?phone=A&kind=app|handheld|host|...&node=<label>
"use strict";

const Q = new URLSearchParams(location.search);
const PHONE = Q.get("phone") || "A";
const KIND = Q.get("kind") || "app";
const NODE_LABEL = Q.get("node") || "";
// How this phone connects (Shell.kt Mode): an app-only phone is the node
// itself (PHONE); a handheld is "through my radio only" (BLE); a host is
// followed from the phone (REMOTE).
// A phone added with internet and a LoRa radio is the phone node with the
// radio as its modem (inet=1&radio=1).
const INET = Q.get("inet") === "1" || KIND === "app";
const MODE = KIND === "host" || KIND === "server" ? "REMOTE" : INET ? "PHONE" : "BLE";
const HAS_RADIO = MODE === "BLE" || Q.get("radio") === "1";

const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
const $ = (s, r = document) => r.querySelector(s);

// ---------- node state (Node.kt) ----------
const N = { myKey: null, keys: {}, verified: {}, safety: {},
  online: true, alive: true, offlineWhy: "",
  me: null, infoAt: 0,
  stats: {}, neighbors: [], log: [], channels: {}, nodes: {}, nick: {}, announces: [],
  msgs: [], nextRow: 1, hostHistory: false, histReq: 0, unread: {}, pending: {}, pendingFiles: {}, fileOut: {}, fileIn: {},
  person: null, lastError: null, traces: [], traceSent: {}, traceRtt: {}, regions: null, sharing: null, radio: null, backbones: [], backbonesNext: [],
  alerts: [], dismissed: new Set(), openConv: null, nextReq: 0, fastPoll: false, fileLimitWaiter: null,
  favUsers: [], notSim: [],
};
const req = () => { N.nextReq = (N.nextReq % 0x6fff) + 1; return N.nextReq; };

function send(f) {
  if (!N.online) return false;
  parent.postMessage({ simPhone: PHONE, frame: Array.from(f) }, "*");
  return true;
}
function note(s) {
  const t = new Date().toTimeString().slice(0, 8);
  N.log = (N.log.concat(`${t}  ${s}`)).slice(-300);
}
const label = (a) => N.nick[a] || (N.nodes[a]?.name ? "~" + N.nodes[a].name : shortAddr(a));
function convTitle(conv) {
  const [k, a] = conv.split(/:(.*)/s);
  return k === "ch" ? "#" + (N.channels[a] || shortAddr(a)) : label(a);
}
const maxText = (conv) => (conv.startsWith("ch:") ? 190 : (N.me?.maxText || 148));
const bytes = (s) => new TextEncoder().encode(s).length;
function heard(addr, f) {
  if (addr === N.me?.addr) return;
  const n = f(Object.assign({ addr, hops: null, lastHeard: 0, name: null }, N.nodes[addr]));
  n.lastHeard = Date.now();
  N.nodes[addr] = n;
}
const byMsgId = (id) => N.msgs.find((m) => m.msgId !== 0n && m.msgId === id);
function setStatus(row, s, msgId) { const m = N.msgs.find((x) => x.id === row); if (m) { m.status = s; if (msgId !== undefined) m.msgId = msgId; } }
function insert(m) { m.id = N.nextRow++; m.msgId = m.msgId ?? 0n; m.hops = m.hops ?? 0; N.msgs.push(m); return m.id; }

function onOpen() {
  send(Cmd.getInfo()); send(Cmd.getName()); send(Cmd.setTime()); send(Cmd.getStats()); send(Cmd.getRegions()); send(Cmd.getSharing()); send(Cmd.getSite());
  if (MODE === "BLE") send(Cmd.getRadio());
  send(Cmd.getPerson());
  note("Connected (simulated node" + (NODE_LABEL ? " " + NODE_LABEL : "") + ")");
}

function sendText(conv, text) {
  const t = text.trim();
  if (!t) return null;
  if (bytes(t) > maxText(conv)) return "The message is too long";
  if (!N.alive) { insert({ conv, mine: true, from: N.me?.addr || "", text: t, ts: Date.now(), status: "queued" }); return null; }
  const id = insert({ conv, mine: true, from: N.me?.addr || "", text: t, ts: Date.now(), status: "sending…" });
  transmit(id, conv, t);
  return null;
}
function transmit(row, conv, t) {
  const [k, a] = conv.split(/:(.*)/s);
  const r = req();
  N.pending[r] = row;
  send(k === "ch" ? Cmd.sendChannel(r, a, t) : Cmd.sendDirect(r, a, t));
}
function flushQueued() {
  if (!N.alive) return;
  const q = N.msgs.filter((m) => m.status === "queued");
  if (!q.length) return;
  q.forEach((m) => { m.status = "sending…"; transmit(m.id, m.conv, m.text); });
  note(`Sent ${q.length} message(s) written while offline`);
}
const joinChannel = (name) => send(Cmd.join(name.trim().replace(/^#/, "")));
function trace(dest) { N.traceSent[dest] = Date.now(); send(Cmd.traceRoute(req(), dest)); }
function personSetup(op, text = "") { N.lastError = null; send(Cmd.personSetup(req(), op, text)); }

// Files (Node.kt sendFile / queryFileLimit / onFileEvent)
const VOICE_MIME = "audio/x-codec2", LORA_FILE = 8192;
const fileMax = () => { const m = N.me?.maxFile > 0 ? N.me.maxFile : 8192; return MODE === "BLE" ? Math.min(m, 8192) : m; };
function fileLabel(mime, name, data) {
  if (mime === VOICE_MIME) return "Voice message" + (data ? ` · ${voiceSecs(data)} s` : "");
  if (mime.startsWith("image/")) return "Photo";
  return `${name} (${Math.ceil((data?.length || 0) / 1024)} KB)`;
}
function voiceSecs(d) { if (d.length < 5) return 0; const frames = d[3] | (d[4] << 8); const ms = d[2] <= 1 ? 20 : 40; return Math.ceil(frames * ms / 1000); }
function queryFileLimit(dest, cb) {
  if (MODE === "BLE") return cb(null);
  let done = false;
  const finish = (ev) => { if (!done) { done = true; N.fileLimitWaiter = null; cb(ev); } };
  N.fileLimitWaiter = (ev) => finish(ev && ev.dest === dest ? ev : null);
  setTimeout(() => finish(null), 1500);
  if (!send(Cmd.getFileLimit(dest))) finish(null);
}
function sendFile(conv, data, mime, name, maxBytes) {
  if (!conv.startsWith("dm:")) return "Files and voice messages go to one person, not to a channel";
  if (!N.alive) return "Not connected — files are not queued; send it when you are online";
  const max = maxBytes ? Math.min(maxBytes, fileMax()) : fileMax();
  if (data.length > max) return `Too large: ${Math.ceil(data.length / 1024)} KB, at most ${Math.floor(max / 1024)} KB here` + (MODE === "BLE" ? " (over LoRa)" : "");
  const url = URL.createObjectURL(new Blob([data], { type: mime }));
  const row = insert({ conv, mine: true, from: N.me?.addr || "", text: fileLabel(mime, name, data), ts: Date.now(), status: "sending…", file: url, mime, data });
  const r = req();
  N.pendingFiles[r] = row;
  const dest = conv.slice(3);
  send(Cmd.fileBegin(r, dest, data.length, mime, name));
  for (let o = 0; o < data.length; o += 240) send(Cmd.fileData(r, o, data.subarray(o, Math.min(data.length, o + 240))));
  send(Cmd.fileEnd(r));
  return null;
}
function onFileEvent(ev) {
  const k = String(ev.fileId);
  switch (ev.t) {
    case "FileStarted": { const row = N.pendingFiles[ev.req]; if (row) { delete N.pendingFiles[ev.req]; N.fileOut[k] = row; setStatus(row, `sending 0/${ev.chunks}`); } break; }
    case "FileIncoming":
      if (Pages.onIncoming(ev)) break;
      if (ev.size <= 0 || ev.size > 16 * 1024 * 1024 || Pages.isPageFile(ev.mime, ev.name)) break;
      heard(ev.from, (n) => n);
      N.fileIn[k] = { row: insert({ conv: "dm:" + ev.from, mine: false, from: ev.from, text: fileLabel(ev.mime, ev.name, null) + " — receiving…", ts: Date.now(), status: "", mime: ev.mime }), buf: new Uint8Array(ev.size), mime: ev.mime, name: ev.name, from: ev.from };
      break;
    case "FileChunk": { if (Pages.onChunk(ev)) break; const f = N.fileIn[k]; if (f) f.buf.set(ev.data.subarray(0, Math.max(0, f.buf.length - ev.offset)), ev.offset); break; }
    case "FileProgress":
      if (!ev.outgoing && Pages.onProgress(ev)) break;
      if (ev.outgoing) { const row = N.fileOut[k]; if (row) setStatus(row, `sending ${ev.done}/${ev.total}`); }
      else { const f = N.fileIn[k]; if (f) { const m = N.msgs.find((x) => x.id === f.row); m.text = fileLabel(f.mime, f.name, null) + ` — receiving ${Math.floor(100 * ev.done / Math.max(1, ev.total))} %`; } }
      break;
    case "FileDone":
      if (!ev.outgoing && Pages.onDone(ev)) break;
      if (ev.outgoing) {
        const row = N.fileOut[k] ?? byMsgId(ev.fileId)?.id;
        delete N.fileOut[k];
        if (row) setStatus(row, !ev.ok ? (ev.text.startsWith("cancelled") ? ev.text : "error: " + ev.text) : ev.text.includes("put in mailbox") ? "filebox" : "delivered", ev.ok && ev.text.includes("put in mailbox") ? ev.fileId : undefined);
      } else {
        const f = N.fileIn[k]; if (!f) break;
        delete N.fileIn[k];
        const m = N.msgs.find((x) => x.id === f.row);
        if (!ev.ok) { m.text = fileLabel(f.mime, f.name, null) + " — " + (ev.text.startsWith("cancelled") ? ev.text : `not received (${ev.text})`); break; }
        m.file = URL.createObjectURL(new Blob([f.buf], { type: f.mime })); m.data = f.buf; m.text = fileLabel(f.mime, f.name, f.buf);
        if (N.openConv !== m.conv) N.unread[m.conv] = (N.unread[m.conv] || 0) + 1;
      }
      break;
  }
}

function incoming(conv, from, text, hops) {
  insert({ conv, mine: false, from, text, ts: Date.now(), status: "", hops });
  if (N.openConv !== conv) N.unread[conv] = (N.unread[conv] || 0) + 1;
}

// Not part of the app: the engine answers what it cannot do yet with an
// error that says so. Shown as a short note so nothing fails silently.
function simNote(text) {
  N.notSim.push(text);
  UI.toast = { text, at: Date.now() };
  clearTimeout(UI.toastTimer);
  UI.toastTimer = setTimeout(() => { UI.toast = null; render(); }, 6000);
}

function onEvent(ev) {
  switch (ev.t) {
    case "Info": N.myKey = ev.identity; N.infoAt = Date.now(); N.me = { addr: ev.addr, maxText: ev.maxText, maxFile: ev.maxFile, repeater: ev.repeater, version: ev.version, name: N.me?.name || "" }; note(`Node ${shortAddr(ev.addr)} (protocol v${ev.version}, ${ev.maxText} bytes per message)`); break;
    case "Name": if (N.me) N.me.name = ev.name; break;
    case "Joined": N.channels[ev.channel] = ev.name; break;
    case "Heard":
      if (ev.identity) N.keys[ev.addr] = ev.identity;
      if (ev.addr !== N.me?.addr && Date.now() - N.infoAt > 3000) {
        const now = Date.now();
        N.announces = [[ev.addr, ev.hops, now]].concat(N.announces.filter((a) => !(a[0] === ev.addr && now - a[2] < 60000))).slice(0, 200);
      }
      heard(ev.addr, (n) => Object.assign(n, { hops: ev.hops }));
      break;
    case "Route": heard(ev.dest, (n) => Object.assign(n, { hops: ev.hops })); break;
    case "NodeInfo": heard(ev.addr, (n) => Object.assign(n, { hops: ev.hops, name: ev.name ?? n.name, mv: ev.mv ?? n.mv, lat: ev.lat ?? n.lat, lon: ev.lon ?? n.lon, role: ev.role ?? n.role, person: ev.person || n.person, prec: ev.prec ?? n.prec })); if (ev.caps & 0x20) Pages.noteSharing(ev.addr); break;
    case "Sent": { const row = N.pending[ev.req]; if (row) { delete N.pending[ev.req]; setStatus(row, "sent", ev.msgId); } break; }
    case "Acked": { const m = byMsgId(ev.msgId); if (m) m.status = "delivered"; break; }
    case "Deposited": { const m = byMsgId(ev.msgId); if (m) m.status = "mailbox"; break; }
    case "CarryAcked": { const m = byMsgId(ev.msgId); if (m) m.status = "carried"; break; }
    case "FileStarted": case "FileIncoming": case "FileChunk": case "FileProgress": case "FileDone": onFileEvent(ev); break;
    case "Call": Calls.onData(ev.from, ev.data); break;
    case "Backbone": if (ev.link === 0) { N.backbones = N.backbonesNext; N.backbonesNext = []; } else N.backbonesNext.push(ev); break;
    case "Error": {
      const row = N.pending[ev.req]; if (row) { delete N.pending[ev.req]; setStatus(row, "error: " + ev.text); }
      const frow = N.pendingFiles[ev.req]; if (frow) { delete N.pendingFiles[ev.req]; setStatus(frow, "error: " + ev.text); }
      if (ev.code === 9) Calls.failed(ev.text);
      Pages.onError(ev);
      N.lastError = ev.text;
      note("Error: " + ev.text);
      // Right after connecting the app asks for settings the engine may not
      // have yet; those go to the log only.
      if (Date.now() - UI.started > 2500) simNote(ev.text);
      break;
    }
    case "FileLimit": N.fileLimitWaiter?.(ev); break;
    case "Person": N.person = ev; break;
    case "PersonPhrase": N.phrase = ev.phrase; break;
    case "DeviceLinked": note(`Device linked: ${shortAddr(ev.device)} (${ev.words})`); UI.adding = false; break;
    case "Direct": heard(ev.from, (n) => Object.assign(n, { hops: ev.hops })); incoming("dm:" + ev.from, ev.from, ev.text, ev.hops); break;
    case "Channel": incoming("ch:" + ev.channel, ev.from, ev.text, ev.hops); break;
    case "Stats": {
      const fresh = ev.items.some(([k]) => k === 1);
      const m = fresh ? Object.fromEntries(Object.entries(N.stats).filter(([k]) => (k >= 60 && k <= 70) || k >= 93)) : Object.assign({}, N.stats);
      for (const [k, v] of ev.items) m[k] = v;
      N.stats = m;
      break;
    }
    case "Radio": N.radio = ev.cfg; break;
    case "Regions": N.regions = ev; break;
    case "Sharing": N.sharing = ev; break;
    case "Site": N.site = ev; UI.site = undefined; break;
    case "Neighbors": N.neighbors = ev.part === 0 ? ev.items : N.neighbors.concat(ev.items); break;
    case "Trace": { const t = N.traceSent[ev.dest]; if (t) { delete N.traceSent[ev.dest]; N.traceRtt[ev.dest] = Date.now() - t; } N.traces = [ev].concat(N.traces).slice(0, 10); break; }
    case "Alert": if (!N.alerts.some((a) => a.key === ev.key)) N.alerts.push(ev); break;
    case "Log": note(ev.text); break;
    case "IdentityChanged": note("The node's identity changed: " + shortAddr(ev.addr)); break;
    // History on the host (Node.kt): the host keeps every message.
    case "HistoryInfo":
      N.hostHistory = true;
      note(`History on the host: ${ev.count} messages (kept for ${ev.days} days)`);
      send(Cmd.histGet(++N.histReq & 0xffff, null, 0, 200));
      break;
    case "HistoryItem": try { onHistory(ev); } catch (e) { note("History item skipped: " + e.message); } break;
    case "HistoryEnd": if (ev.more && /^0+$/.test(ev.conv)) send(Cmd.histGet(++N.histReq & 0xffff, null, ev.oldest, 200)); break;
    case "ReadMark": {
      const c = convOf(ev.conv);
      if (ev.unread > 0 && N.openConv !== c) N.unread[c] = ev.unread; else delete N.unread[c];
      break;
    }
    case "Deleted": {
      const c = convOf(ev.conv), text = utf8d.decode(ev.content), mine = (ev.flags & 1) !== 0;
      if (ev.flags & 2) N.msgs = N.msgs.filter((m) => m.conv !== c);
      else N.msgs = N.msgs.filter((m) => !(m.conv === c && m.mine === mine && m.text === text && Math.abs(m.ts - ev.unix * 1000) < 120000));
      break;
    }
  }
}

const utf8d = new TextDecoder();
const convOf = (addr) => (N.channels[addr] !== undefined ? "ch:" : "dm:") + addr;
const HIST_STATUS = ["", "sent", "delivered", "mailbox", "carried"];

/** The host's copy of a message: import it once (by the host's id), as Node.kt onHistory. */
function onHistory(ev) {
  if (ev.kind === 3) return; // files: the app keeps them itself
  const conv = (ev.kind === 2 ? "ch:" : "dm:") + ev.conv, text = utf8d.decode(ev.content);
  const st = ev.outgoing ? HIST_STATUS[ev.st] ?? "sent" : "";
  if (N.msgs.some((m) => m.hid === ev.id)) return;
  const own = ev.outgoing && ev.msgId !== 0n ? byMsgId(ev.msgId) : null;
  if (own) { own.hid = ev.id; own.status = st; return; }
  // A message already shown live: adopt it instead of showing it twice.
  const same = N.msgs.find((m) => m.hid === undefined && m.conv === conv && m.mine === ev.outgoing && m.text === text && (ev.outgoing || m.from === ev.from) && Math.abs(m.ts - ev.ts * 1000) < 120000);
  if (same) { same.hid = ev.id; return; }
  const row = insert({ conv, mine: ev.outgoing, from: ev.from, text, ts: ev.ts * 1000, status: st, msgId: ev.msgId, hops: ev.hops });
  N.msgs.find((m) => m.id === row).hid = ev.id;
  N.msgs.sort((a, b) => a.ts - b.ts);
}

/** Removes a message here and from the host's history (not from the other person's phone). */
function deleteMessage(m) {
  N.msgs = N.msgs.filter((x) => x.id !== m.id);
  if (N.hostHistory && !m.mime) send(Cmd.histDelete(m.conv.split(/:(.*)/s)[1], m.mine ? 1 : 0, Math.floor(m.ts / 1000), utf8.encode(m.text)));
}

/** Can this message still be stopped (a file on its way, or waiting)? As Node.kt cancellable. */
function cancellable(m) {
  if (m.mine) return m.status === "queued" || m.status.startsWith("sending") || m.status === "filebox" || (!!m.mime && m.status === "sent");
  return Object.values(N.fileIn).some((f) => f.row === m.id);
}

/** Stops a file on its way or a waiting message, and removes it (Node.kt cancel). */
function cancelMsg(m) {
  if (!m.mine) {
    const e = Object.entries(N.fileIn).find(([, f]) => f.row === m.id);
    if (e) { send(Cmd.cancelFile(BigInt(e[0]))); delete N.fileIn[e[0]]; m.text = fileLabel(e[1].mime, e[1].name, null) + " — cancelled"; }
    return;
  }
  const o = Object.entries(N.fileOut).find(([, row]) => row === m.id);
  if (o) { send(Cmd.cancelFile(BigInt(o[0]))); delete N.fileOut[o[0]]; }
  if (m.status === "filebox" && m.msgId !== 0n) send(Cmd.cancelFile(m.msgId));
  for (const [k, row] of Object.entries(N.pendingFiles)) if (row === m.id) delete N.pendingFiles[k];
  for (const [k, row] of Object.entries(N.pending)) if (row === m.id) delete N.pending[k];
  deleteMessage(m);
}

// ---------- calls (Calls.kt): signalling over SendCall 0x27 ----------
const Calls = {
  RING: 1, ANSWER: 2, END: 3, AUDIO: 4,
  s: { phase: "IDLE", peer: "", started: 0, muted: false, speaker: false, note: "" }, id: 0,
  possible: () => MODE === "PHONE" || MODE === "REMOTE",
  frame(kind, extra = []) { const b = new Uint8Array(5 + extra.length); const v = new DataView(b.buffer); b[0] = kind; v.setInt32(1, this.id, true); b.set(extra, 5); return b; },
  send(kind, extra) { send(Cmd.sendCall(this.s.peer, this.frame(kind, extra))); },
  start(peer, mode = 0) {
    if (this.s.phase !== "IDLE") return;
    this.id = crypto.getRandomValues(new Int32Array(1))[0];
    this.s = { phase: "CALLING", peer, started: 0, muted: false, speaker: false, note: "" };
    this.send(this.RING, mode > 0 ? [mode] : []);
    setTimeout(() => { if (this.s.phase === "CALLING" && this.s.peer === peer) { this.send(this.END); this.stop("No answer"); } }, 45000);
    render();
  },
  answer() { if (this.s.phase !== "RINGING") return; this.send(this.ANSWER); this.begin(); },
  hangup() { if (this.s.phase === "IDLE") return; this.send(this.END); this.stop(""); },
  failed(why) { if (this.s.phase !== "IDLE") this.stop(why); },
  stop(why) { this.s = { phase: "IDLE", peer: "", note: why }; if (why) note("Call: " + why); render(); },
  begin() { this.s = Object.assign({}, this.s, { phase: "ACTIVE", started: Date.now() }); render(); },
  onData(from, d) {
    if (d.length < 5) return;
    const kind = d[0], cid = new DataView(d.buffer, d.byteOffset).getInt32(1, true);
    if (kind === this.RING) {
      if (this.s.phase !== "IDLE") { const b = new Uint8Array(5); b[0] = this.END; new DataView(b.buffer).setInt32(1, cid, true); send(Cmd.sendCall(from, b)); return; }
      this.id = cid; this.s = { phase: "RINGING", peer: from }; return;
    }
    if (from !== this.s.peer || cid !== this.id) return;
    if (kind === this.ANSWER && this.s.phase === "CALLING") this.begin();
    else if (kind === this.END) this.stop(this.s.phase === "CALLING" ? "Rejected or busy" : "The other side hung up");
  },
};

// ---------- maarse:// pages (Pages.kt), drawn by the web client's own MU code ----------
const PAGE_MIME = "text/x-maarse-page;deflate";
const Pages = {
  url: "", status: "", loading: false, history: [], forward: [], recent: [], cache: new Map(), waits: new Set(), files: {}, pics: {}, lora: {}, sharing: new Set(), favPages: [], partial: null, startQ: "", pageBytes: 0, pageAt: 0, reqs: {},
  parse(s, base) {
    const t = String(s || "").trim();
    if (t.startsWith("/") && base) return { addr: base.addr, path: t.replace(/^\/+|\/+$/g, "") || "index" };
    const m = t.replace(/^maarse:\/\//i, "").match(/^([0-9a-fA-F]{32})(\/.*)?$/);
    if (!m && base && /^[a-z0-9_][a-z0-9_./-]*$/.test(t)) return { addr: base.addr, path: t.replace(/\/+$/, "") || "index" };
    if (!m) return null;
    return { addr: m[1].toLowerCase(), path: (m[2] || "").replace(/^\/+|\/+$/g, "") || "index" };
  },
  str: (u) => `maarse://${u.addr}/${u.path === "index" ? "" : u.path}`,
  key: (addr, path) => addr + "/" + path,
  cur() { return this.parse(this.url); },
  isPageFile: (mime, name) => mime === PAGE_MIME || (name.startsWith("_") && name.includes("/")),
  noteSharing(a) { this.sharing.add(a); },
  overLora(a) { return this.lora[a] !== false; },
  askRoute(addr) { queryFileLimit(addr, (l) => { this.lora[addr] = l == null || l.viaLora || l.mailbox; render(); }); },
  title(markup) {
    const m = markup.match(/^@title\s+(.+)$/m) || markup.match(/^#{1,3}\s+(.+)$/m);
    return m ? m[1].replace(/^->\s*(.*?)\s*<-\s*$/, "$1").replace(/\{!?[a-z]+:([^{}]+)\}/g, "$1").replace(/[*`~]/g, "").trim().slice(0, 80) : "";
  },
  siteTitle(a) { const c = this.cache.get(a + "/index"); return c ? this.title(c.markup) : ""; },
  open(input, push = true) {
    const u = this.parse(input, this.cur());
    if (!u) { this.status = "Invalid address. Write maarse://<32 hex characters>/path"; render(); return; }
    if (this.url && push && this.url !== this.str(u)) { this.history.push(this.url); this.forward = []; }
    this.url = this.str(u);
    this.loading = true; this.partial = null;
    const key = this.key(u.addr, u.path);
    setTimeout(() => { if (this.loading && this.url === this.str(u) && this.waits.has(key)) { this.loading = false; this.status = "No answer from the node (is it online, and does it have pages?)"; render(); } }, 60000);
    if (!(u.addr in this.lora)) this.askRoute(u.addr);
    this.status = this.cache.has(key) ? "From this session's copy – fetching a new one…" : "Fetching…";
    this.waits.add(key);
    const r = req(); this.reqs[r] = key;
    if (!send(Cmd.requestPage(r, u.addr, u.path))) this.status = "Not connected";
    render();
  },
  back() { const u = this.history.pop(); if (u) { if (this.url) this.forward.push(this.url); this.open(u, false); } },
  fwd() { const u = this.forward.pop(); if (u) { if (this.url) this.history.push(this.url); this.open(u, false); } },
  reload() { if (this.url) this.open(this.url, false); },
  home() { if (this.url) { this.history.push(this.url); this.forward = []; } this.url = ""; this.loading = false; this.status = ""; render(); },
  requestPicture(addr, path) {
    const key = this.key(addr, path);
    if (this.waits.has(key)) return;
    this.waits.add(key); this.pics[key] = { s: "asking" };
    const r = req(); this.reqs[r] = key;
    if (!send(Cmd.requestPage(r, addr, path))) { this.waits.delete(key); this.pics[key] = { s: "failed", why: "not connected" }; }
    setTimeout(() => { if (this.waits.has(key)) { this.waits.delete(key); this.pics[key] = { s: "failed", why: "no answer" }; render(); } }, 120000);
    render();
  },
  // The engine refused the request (Pages not simulated yet): say so on the page.
  onError(ev) {
    const key = this.reqs[ev.req]; if (!key) return;
    delete this.reqs[ev.req]; this.waits.delete(key);
    if (this.pics[key]) this.pics[key] = { s: "failed", why: ev.text };
    else if (this.url && this.key(this.cur().addr, this.cur().path) === key) { this.loading = false; this.status = "Error: " + ev.text; }
  },
  onIncoming(ev) {
    const key = this.key(ev.from, ev.name);
    if (!this.waits.has(key)) return false;
    const pic = ev.name.startsWith("_");
    if (!pic && ev.mime !== PAGE_MIME) return false;
    if (ev.size <= 0 || ev.size > 2 * 1024 * 1024) return false;
    this.waits.delete(key);
    this.files[String(ev.fileId)] = { key, pic, mime: ev.mime, buf: new Uint8Array(ev.size) };
    if (pic) this.pics[key] = { s: "busy", pct: 0 };
    return true;
  },
  onChunk(ev) { const f = this.files[String(ev.fileId)]; if (!f) return false; f.buf.set(ev.data.subarray(0, Math.max(0, f.buf.length - ev.offset)), ev.offset); return true; },
  onProgress(ev) {
    const f = this.files[String(ev.fileId)]; if (!f) return false;
    const pct = Math.floor(100 * ev.done / Math.max(1, ev.total));
    if (f.pic) this.pics[f.key] = { s: "busy", pct }; else this.status = `Receiving… ${pct} %`;
    return true;
  },
  onDone(ev) {
    const id = String(ev.fileId), f = this.files[id]; if (!f) return false;
    delete this.files[id];
    if (!ev.ok) { if (f.pic) this.pics[f.key] = { s: "failed", why: ev.text }; else { this.status = "Error: " + ev.text; this.loading = false; } return true; }
    if (f.pic) { this.pics[f.key] = f.mime === PAGE_MIME ? { s: "failed", why: "missing on the node" } : { s: "got", url: URL.createObjectURL(new Blob([f.buf], { type: f.mime })) }; return true; }
    new Response(new Blob([f.buf]).stream().pipeThrough(new DecompressionStream("deflate-raw"))).text().then((m) => {
      this.cache.set(f.key, { markup: m });
      const from = f.key.split("/")[0];
      this.noteSharing(from); this.askRoute(from);
      const cur = this.cur();
      if (cur && this.key(cur.addr, cur.path) === f.key) {
        this.status = ""; this.loading = false; this.pageBytes = f.buf.length; this.pageAt = Date.now();
        this.recent = [[this.url, this.title(m)]].concat(this.recent.filter((r) => r[0] !== this.url)).slice(0, 20);
      }
      render();
    }).catch(() => { this.status = "Could not unpack the page"; render(); });
    return true;
  },
};

let MU = null; // { renderMarkup, pageTitle } from the web client
Reuse.markup({
  pages: Pages, state: { view: "app", me: null, nodeInfo: null, files: new Map(), favs: { p: [] }, get nextReq() { return req(); }, set nextReq(v) {} },
  openPage: (u, push) => Pages.open(u, push !== false), label, parsePageUrl: (s, b) => Pages.parse(s, b), pageUrl: (p) => Pages.str(p), pageKey: (a, p) => Pages.key(a, p),
  pagePicture: (caption, src, style, base) => pagePicture(caption, src, style, base), transport: { send }, Cmd, log: note, siteTitle: (a) => Pages.siteTitle(a),
  requestPicture: (a, p) => Pages.requestPicture(a, p),
}).then((m) => { MU = m; render(); }).catch((e) => note("Pages renderer: " + e.message));

function pagePicture(caption, src, style, base) {
  const path = `_${style || "grey"}/${src.replace(/^\/+/, "")}`;
  const key = Pages.key(base.addr, path);
  const p = Pages.pics[key];
  const box = document.createElement("div");
  box.className = "picbox";
  if (p?.s === "got") { const img = document.createElement("img"); img.src = p.url; img.alt = caption; box.append(img); }
  else box.textContent = `🖼 ${caption || src} · ` + (!p ? (Pages.overLora(base.addr) ? "tap to load over LoRa" : "tap to load") : p.s === "busy" ? `Receiving · ${p.pct} %` : p.s === "asking" ? "asking…" : "not loaded: " + p.why);
  box.onclick = () => { if (!p || p.s === "failed") Pages.requestPicture(base.addr, path); };
  return box;
}

// ---------- navigation (Shell.kt Nav): four places, Settings from the avatar ----------
const TABS = [["CHATS", "Chats", "chat"], ["MAP", "Map", "map"], ["CONTACTS", "Nodes", "people"], ["NETWORK", "Mesh", "hub"]];
const UI = {
  tab: "CHATS", stacks: { CHATS: [], MAP: [], CONTACTS: [], NETWORK: [] }, sheet: false, dialog: null, toast: null, started: Date.now(),
  draft: {}, filter: "", annQuery: "", shown: null, err: null, rec: null, dark: false, scroll: {}, editingUrl: false,
  seg: 0, chatF: "All", nodeF: "All", mapF: "All", mapAprs: false, mapSel: null, advanced: false, menu: false,
};
const topScreen = () => UI.stacks[UI.tab].at(-1) || { s: "home" };
function go(s) { UI.stacks[UI.tab].push(s); render(); }
function back() { const st = UI.stacks[UI.tab]; if (st.length) st.pop(); else if (UI.tab !== "CHATS") UI.tab = "CHATS"; render(); }
// A tap on a place shows its top. Pages is a part of Nodes (second segment).
function select(t) { UI.stacks[t] = []; UI.tab = t; UI.menu = false; render(); }
function showPages() { UI.stacks.CONTACTS = []; UI.tab = "CONTACTS"; UI.seg = 1; }

// ---------- small pieces (Design.kt, Common.kt, Kit.kt) ----------
const AV_L = ["#3B6EA8", "#6B5B95", "#B5651D", "#2E7D8C", "#556B2F", "#9C4A6E", "#2F7D5B", "#7A5C2E"];
const AV_D = ["#5B8CC6", "#8A7AB5", "#C98447", "#4B9DAC", "#7A8F4F", "#BA6A8E", "#4F9D7B", "#9C7C4C"];
function hashCode(s) { let h = 0; for (let i = 0; i < s.length; i++) h = (Math.imul(31, h) + s.charCodeAt(i)) | 0; return h; }
const avatarColor = (key) => (UI.dark ? AV_D : AV_L)[(hashCode(key) & 0x7fffffff) % 8];
function initials(title) {
  const t = title.trim().replace(/^~/, "");
  if (t.startsWith("#")) return "#";
  const w = t.split(/[ ·-]/).filter((x) => x.trim());
  return !w.length ? "?" : w.length === 1 ? [...w[0]][0].toUpperCase() : ([...w[0]][0] + [...w[1]][0]).toUpperCase();
}
// Kit.kt friendlyName / avatarTitle: a person known only by their 8 hex characters.
const friendlyName = (t) => (/^[0-9a-f]{8}$/.test(t) ? "Unnamed · " + t.slice(0, 4) : t);
const isUnnamed = (t) => friendlyName(t) !== t || t.startsWith("Unnamed · ");
const avatarTitle = (t) => (isUnnamed(t) ? "?" : t);
const plural = (n, one, many = one + "s") => `${n} ${n === 1 ? one : many}`;
const hopsText = (h) => (h == null ? null : h === 0 ? "Nearby" : plural(h, "hop"));
function kindOf(n) { if (n.person || n.role === 0) return "Person"; if (n.role != null && n.role >= 1 && n.role <= 3) return "Repeater"; return "Node"; }
function snrOf(addr) { return N.neighbors.find((x) => addr.startsWith(x.prefix))?.snr ?? null; }
function signalBars(snr) {
  const on = snr == null ? 0 : snr >= 8 ? 4 : snr >= 4 ? 3 : snr >= 0 ? 2 : snr > -12 ? 1 : 0;
  return `<span class="sbars">${[5, 8, 11, 14].map((h, i) => `<i style="height:${h}px" class="${i < on ? "on" : ""}"></i>`).join("")}</span>`;
}
const avatar = (title, key, size = 48) => `<div class="av" style="width:${size}px;height:${size}px;background:${avatarColor(key)};font-size:${(size * 0.38).toFixed(1)}px">${esc(initials(title))}</div>`;
const chipRow = (items, sel, act) => `<div class="chips">${items.map((l) => `<button class="chip${l === sel ? " sel" : ""}" data-act="${act}" data-v="${esc(l)}">${esc(l)}</button>`).join("")}</div>`;
const segmented = (items, sel, act) => `<div class="seg">${items.map((l, i) => `<button class="${i === sel ? "on" : ""}" data-act="${act}" data-i="${i}">${esc(l)}</button>`).join("")}</div>`;
const slabel = (t) => `<div class="slabel">${esc(t)}</div>`;
// Message text with its links tappable (Kit.kt MessageText): web addresses and maarse:// pages.
const LINK_RE = /\b(?:https?:\/\/|www\.|maarse:\/\/[0-9a-f]{32}(?:\/|\b))[^\s<>"]*/gi;
function linkify(text) {
  let out = "", at = 0, m;
  LINK_RE.lastIndex = 0;
  while ((m = LINK_RE.exec(text))) {
    let end = m.index + m[0].length;
    while (end > m.index && ".,;:!?)]}'”»".includes(text[end - 1])) end--;
    const shown = text.slice(m.index, end);
    if (shown.length < 5) continue;
    out += esc(text.slice(at, m.index));
    const target = /^www\./i.test(shown) ? "https://" + shown : shown;
    out += /^maarse:/i.test(target) ? `<a class="lnk" data-act="pageLink" data-u="${esc(target)}">${esc(shown)}</a>` : `<a class="lnk" href="${esc(target)}" target="_blank" rel="noopener">${esc(shown)}</a>`;
    at = end;
  }
  return out + esc(text.slice(at));
}
function time(ms) {
  const d = new Date(ms), today = d.toDateString() === new Date().toDateString();
  return today ? d.toTimeString().slice(0, 5) : d.toLocaleDateString("en-GB", { day: "numeric", month: "short" }) + " " + d.toTimeString().slice(0, 5);
}
function deliveryIcon(status, channel) {
  let [ic, col, lbl] = ["schedule", "var(--on-surface-v)", "Sending"];
  if (status === "delivered" || status === "carried") [ic, col, lbl] = ["doneAll", "var(--primary)", "Delivered"];
  else if (status === "mailbox") [ic, col, lbl] = ["mail", "var(--amber)", "Waiting in a post office"];
  else if (status === "filebox") [ic, col, lbl] = ["mail", "var(--amber)", "Kept by your node until they are reachable"];
  else if (status === "sent") [ic, col, lbl] = ["done", "var(--on-surface-v)", channel ? "Sent" : "Sent, waiting for receipt"];
  else if (status === "queued") [ic, col, lbl] = ["schedule", "var(--amber)", "Waiting for a connection"];
  else if (status.startsWith("error") || status.startsWith("cancelled")) [ic, col, lbl] = ["error", "var(--error)", status];
  return `<span title="${esc(lbl)}" style="color:${col}">${icon(ic, 15)}</span>`;
}
function statusText(s, channel) {
  if (channel && s === "sent") return ["Sent to the channel", null];
  if (s === "delivered") return ["✓ Delivered", "var(--green)"];
  if (s === "carried") return ["✓ Delivered (carried by others)", "var(--green)"];
  if (s === "mailbox") return ["✉ Waiting in a post office", "var(--amber)"];
  if (s === "filebox") return ["✉ Kept by your node until they are reachable", "var(--amber)"];
  if (s === "sent") return ["Sent, waiting for receipt", null];
  if (s === "queued") return ["Waiting — no connection. Sent when you are back online", "var(--amber)"];
  if (s.startsWith("error")) return [s[0].toUpperCase() + s.slice(1), "var(--error)"];
  if (s.startsWith("cancelled")) return ["✕ " + s[0].toUpperCase() + s.slice(1), "var(--error)"];
  return [s, null];
}
const gtitle = (t) => `<div class="gtitle">${esc(t)}</div>`;
const hint = (t) => `<div class="hint">${esc(t)}</div>`;
const group = (rows) => `<div class="group">${rows.join("")}</div>`;
const grow = (labelT, sub, act, last = false, lead = "") =>
  `<div class="gr" data-act="${act}">${lead}<div class="grow col" style="gap:2px"><div class="bl">${esc(labelT)}</div>${sub ? `<div class="bs mute">${esc(sub)}</div>` : ""}</div>${icon("chevron", 24, "chev")}</div>${last ? "" : '<div class="div"></div>'}`;
const card2 = (inner, style = "") => `<div class="card2" style="${style}">${inner}</div>`;
const modeName = (m) => ({ PHONE: "Phone node", BLE: "Radio over Bluetooth", REMOTE: "Home computer", SERVER: "Server on this phone" })[m];

function connectionBanner() {
  if (N.alive) return "";
  return `<div class="banner" data-act="sheet"><span class="dot" style="background:var(--amber)"></span><div class="col"><div class="sb">No connection</div><div class="bs">${esc(N.offlineWhy || "The node is down (power or failure in the simulation).")}</div></div></div>`;
}
function alertCard(a, hide) {
  const ended = Date.now() >= a.endsMs, drill = a.status === 1 || a.status === 2, loud = a.kind !== 2 && a.status === 0 && a.severity >= 2;
  const bg = ended ? "var(--surface-v)" : drill ? "#3B5B8C" : loud ? "#C0392B" : "#B7791F";
  const st = Names.ALERT_STATUS[a.status] || "";
  const from = a.name || "trusted key " + shortAddr(a.issuer);
  const how = a.trust === 1 ? "verified by certificate" : a.trust === 2 ? "verified (old format, no expiry)" : "verified by key";
  return `<div class="alert" style="background:${bg};color:${ended ? "var(--on-surface-v)" : "#fff"}"><div class="row"><b>${st ? esc(st) + " · " : ""}</b><b class="grow">${esc(a.kind === 2 ? "Cancelled: alert " + a.reference : (Names.ALERT_EVENTS[a.event] || "Alert") + (a.kind === 1 ? " (update)" : ""))}</b><span>${esc(Names.ALERT_SEVERITY[a.severity] || "")}</span></div>${a.text ? `<div class="bl">${esc(a.text)}</div>` : ""}<div class="lsm">From ${esc(from)} · ${how} · issued ${time(a.issued * 1000)} · valid until ${time(a.endsMs)} · ${a.hops} hops · no. ${a.serial}</div>${hide ? `<button class="btn text" style="color:inherit;align-self:flex-start" data-act="hideAlert" data-k="${esc(a.key)}">Hide</button>` : ""}</div>`;
}

// ---------- screens ----------
function home() {
  const name = N.me?.name || "?";
  const title = TABS.find((t) => t[0] === UI.tab)[1];
  let body = "";
  if (UI.tab === "CHATS") body = chatsScreen();
  else if (UI.tab === "MAP") body = mapScreen();
  else if (UI.tab === "CONTACTS") body = contactsScreen();
  else if (UI.tab === "NETWORK") body = networkScreen();
  // The title of the place; the avatar opens Settings (Shell.kt Home).
  return `<div class="homehead"><div class="hs">${esc(title)}</div><div class="avbox"><div data-act="me" style="cursor:pointer;border-radius:50%" title="Settings">${avatar(avatarTitle(name), N.me?.addr || "me", 40)}</div></div></div>${connectionBanner()}<div class="main">${body}</div>`;
}

function convList() {
  const last = new Map();
  for (const m of N.msgs) last.set(m.conv, m);
  const convs = [...last.values()].sort((a, b) => b.ts - a.ts).map((m) => m.conv);
  for (const ch of Object.keys(N.channels)) if (!last.has("ch:" + ch)) convs.push("ch:" + ch);
  return { convs, last };
}
// The alert card on top of Chats, only when a verified alert is live and loud (Chats.kt AlertCards).
function alertCards() {
  const live = N.alerts.filter((a) => a.kind !== 2 && a.status === 0 && a.severity >= 2 && Date.now() < a.endsMs && !N.dismissed.has(a.key)).slice(-2).reverse();
  if (!live.length) return "";
  return `<div style="padding-top:4px">${live.map((a) => `<div data-act="net" data-p="ALERTS" style="cursor:pointer">${alertCard(a, true)}</div>`).join("")}</div>`;
}
const CHAT_FILTERS = ["All", "Unread", "People", "Channels"];
function chatRow(c, m, n) {
  const title = friendlyName(convTitle(c)), channel = c.startsWith("ch:");
  const prev = m ? (m.mine ? "" : channel ? label(m.from) + ": " : "") + m.text : "No messages yet";
  return `<div class="li" data-act="open" data-c="${esc(c)}">${avatar(avatarTitle(title), c.split(/:(.*)/s)[1])}<div class="grow col" style="gap:3px"><div class="row" style="gap:8px"><div class="grow ell t">${esc(title)}</div>${m ? `<span class="lsm" style="color:${n ? "var(--primary)" : "var(--on-surface-v)"}">${time(m.ts)}</span>` : ""}</div><div class="row" style="gap:6px">${m?.mine ? deliveryIcon(m.status, channel) : ""}<div class="grow ell bm mute">${esc(prev)}</div>${n ? `<span class="count">${n}</span>` : ""}</div></div></div>`;
}
function chatsScreen() {
  const { convs, last } = convList();
  const f = UI.chatF, unread = (c) => (N.unread[c] || 0) > 0;
  const ch = convs.filter((c) => c.startsWith("ch:") && (f === "All" || f === "Channels" || (f === "Unread" && unread(c))));
  const dm = convs.filter((c) => c.startsWith("dm:") && (f === "All" || f === "People" || (f === "Unread" && unread(c))));
  const nothing = !ch.length && !dm.length;
  const empty = !nothing ? "" : `<div class="col" style="padding:24px;gap:6px">${!convs.length && f === "All"
    ? `<div class="tm" style="font-weight:400">No conversations yet</div><div class="bm mute">Join a channel or write to someone with the button below. People who write to you show up here.</div>`
    : `<div class="bm mute">${f === "Unread" ? "Nothing unread." : "Nothing here yet."}</div>`}</div>`;
  return `${chipRow(CHAT_FILTERS, f, "chatF")}<div class="scroll pb88" data-scroll="chats">${alertCards()}${empty}${ch.length ? slabel("Channels") + ch.map((c) => chatRow(c, last.get(c), N.unread[c] || 0)).join("") : ""}${dm.length ? slabel("Direct") + dm.map((c) => chatRow(c, last.get(c), N.unread[c] || 0)).join("") : ""}</div><button class="fab" data-act="newchat" title="New chat">${icon("edit")}</button>`;
}
// New chat (Chats.kt NewChatScreen): a sub-page with three ways, your people, the address as a last resort.
function peopleReach(n) { return n.hops == null ? (n.lastHeard > 0 ? "Heard " + time(n.lastHeard) : "Not heard yet") : n.hops === 0 ? "Nearby · direct" : `Reachable · ${plural(n.hops, "hop")}`; }
const lead = (ic) => `<div class="rowic">${icon(ic, 20)}</div>`;
function newChatScreen() {
  const people = Object.values(N.nodes).filter((n) => n.addr !== N.me?.addr && (n.name || N.nick[n.addr])).sort((a, b) => b.lastHeard - a.lastHeard).slice(0, 12);
  return `<div class="scroll pb24" data-scroll="newchat">${group([
    grow("Join or create a channel", "#public, #aarhus or your own channel", "dlgOpen\" data-k=\"channel", false, lead("tag")),
    grow("Add someone with a QR code", "Scan the code on their screen", "qr", false, lead("qr")),
    grow("Add someone from a link", "Paste the link they sent you", "dlgOpen\" data-k=\"link", true, lead("link"))])}
    ${UI.ncErr ? `<div class="bs err" style="padding:8px 20px">${esc(UI.ncErr)}</div>` : ""}
    ${people.length ? slabel("Your people") + group(people.map((n, i) => { const t = friendlyName(label(n.addr)); return grow(t, peopleReach(n), "open\" data-c=\"dm:" + n.addr, i === people.length - 1, avatar(avatarTitle(t), n.addr, 40)); })) : ""}
    <button class="btn text" style="margin:4px 8px;height:48px" data-act="dlgOpen" data-k="address">More ways to add: type a 32 character address</button>
    ${hint("Public channels can be read and written by anyone, and messages can appear on the public Denmark map. Sender names are not verified.")}</div>`;
}
function reachText(conv) {
  if (conv.startsWith("ch:")) return "Channel";
  const n = N.nodes[conv.slice(3)];
  if (!n) return "Not heard yet";
  return n.hops == null ? "Heard " + time(n.lastHeard) : n.hops === 0 ? "Nearby · direct" : `Reachable · ${n.hops} hops`;
}
function fileProgress(m) {
  if (m.mine) {
    if (!m.file || !m.status.startsWith("sending")) return null;
    const p = m.status.replace("sending", "").trim().split("/");
    const done = parseFloat(p[0]), total = parseFloat(p[1]);
    return !(total > 0) || !(done > 0) ? -1 : Math.min(1, done / total);
  }
  if (m.file) return null;
  const i = m.text.lastIndexOf("receiving");
  if (i < 0) return null;
  const pct = parseFloat(m.text.slice(i + 9));
  return Number.isFinite(pct) ? Math.min(1, pct / 100) : -1;
}
// One message (Chats.kt Bubble): short text keeps the time and tick on the same line; links are tappable;
// the delivery in words shows under my last message and on tap; received messages carry a route chip.
function bubble(m, isDm, lastOwn) {
  const mine = m.mine;
  let att = "";
  if (m.file && m.mime?.startsWith("image/")) att = `<img src="${m.file}" class="${m.mime === "image/png" ? "px" : ""}" alt="Picture">`;
  else if (m.file && m.mime === VOICE_MIME) att = `<div class="row"><button class="iconbtn on" data-act="play" data-id="${m.id}" title="Play">${icon(UI.playing === m.id ? "stop" : "play")}</button><span>${esc(m.text)}</span></div>`;
  else if (m.file) att = `<div class="row" style="padding:4px 0">${icon("file")}<a class="pri sb" href="${m.file}" download style="text-decoration:none">&nbsp; Open</a></div>`;
  const p = fileProgress(m);
  const prog = p == null ? "" : `<div class="prog${p < 0 ? " ind" : ""}"><i style="width:${p < 0 ? 30 : p * 100}%"></i></div><div class="lsm mute">${p < 0 ? (mine ? "Waiting for the recipient…" : "Receiving…") : `${mine ? "Sending" : "Receiving"} ${Math.floor(p * 100)} %`}</div>`;
  const plain = !m.file || !(m.mime === VOICE_MIME || m.mime?.startsWith("image/"));
  const compact = !m.file && p == null && m.text.length <= 22 && !m.text.includes("\n");
  const meta = `<div class="meta">${new Date(m.ts).toTimeString().slice(0, 5)}${mine ? deliveryIcon(m.status, !isDm) : ""}</div>`;
  let open = "";
  if (UI.shown === m.id || (mine && lastOwn)) {
    const [w, c] = statusText(m.status, !isDm);
    open = `<div class="lsm" style="color:${c || "var(--on-surface-v)"}">${esc(mine ? w : m.hops > 0 ? `Came over ${plural(m.hops, "hop")}` : "Came directly")}</div>`;
  }
  const sender = !mine && !isDm ? `<div class="sender" style="color:${avatarColor(m.from)}" data-act="contact" data-a="${m.from}">${esc(label(m.from))}</div>` : "";
  const body = compact ? `<div class="crow"><span>${linkify(m.text)}</span>${meta}</div>` : `${plain ? `<div>${linkify(m.text)}</div>` : ""}${meta}`;
  return `<div class="brow${mine ? " mine" : ""}"><div class="bcol"><div class="bubble" data-act="bubble" data-id="${m.id}">${sender}${att}${prog}${body}${open}</div>${!mine && m.hops > 0 ? `<span class="rchip">${plural(m.hops, "hop")}</span>` : ""}</div></div>`;
}
function chatScreen(conv) {
  // Always tell the host when a chat is opened (Node.kt markRead).
  if (N.openConv !== conv && N.hostHistory) send(Cmd.histMarkRead(conv.split(/:(.*)/s)[1], 0));
  N.openConv = conv;
  if (N.unread[conv]) delete N.unread[conv];
  const isDm = conv.startsWith("dm:"), title = friendlyName(convTitle(conv)), peer = conv.split(/:(.*)/s)[1];
  const msgs = N.msgs.filter((m) => m.conv === conv);
  let list = "", lastDay = "";
  const lastOwnId = msgs.filter((x) => x.mine).at(-1)?.id;
  for (const m of msgs) {
    const day = new Date(m.ts).toLocaleDateString("en-GB", { weekday: "long", day: "numeric", month: "short" }).replace(",", "");
    if (day !== lastDay) { lastDay = day; list += `<div class="day"><span>${esc(day)}</span></div>`; }
    list += bubble(m, isDm, m.id === lastOwnId);
  }
  const text = UI.draft[conv] || "", max = maxText(conv), used = bytes(text);
  const canSend = N.me && text.trim() && used <= max;
  let comp;
  if (UI.rec) {
    const secs = Math.floor((Date.now() - UI.rec.started) / 1000);
    comp = `<button class="iconbtn on" data-act="recCancel" title="Cancel recording">${icon("close")}</button><div class="rec"><span class="dot" style="background:var(--error)"></span><span>&nbsp; Recording  0:${String(secs).padStart(2, "0")} / 0:20</span></div><button class="round" data-act="recSend" title="Send voice message">${icon("send")}</button>`;
  } else {
    comp = (isDm ? `<button class="iconbtn on" data-act="attach" title="Send a picture or file" ${N.me ? "" : "disabled"}>${icon("attach")}</button>` : "") +
      `<div class="tf"><textarea id="composer" rows="1" placeholder="${N.alive ? "Message" : "Not connected — the message waits"}" ${N.me ? "" : "disabled"}>${esc(text)}</textarea>${used > max * 3 / 4 ? `<span class="bm" style="color:${used > max ? "var(--error)" : "var(--on-surface-v)"}">${used}/${max}</span>` : ""}</div>` +
      (isDm && !text.trim() ? `<button class="round" data-act="mic" title="Record a voice message" ${N.me ? "" : "disabled"}>${icon("mic")}</button>` : `<button class="round" data-act="send" title="Send" ${canSend ? "" : "disabled"}>${icon("send")}</button>`);
  }
  return `<div class="chat"><div class="chathead"><button class="iconbtn on" data-act="back" title="Back">${icon("back")}</button><div class="who" ${isDm ? `data-act="contact" data-a="${peer}"` : ""}>${avatar(avatarTitle(title), peer, 40)}<div class="col" style="min-width:0"><div class="sb ell">${esc(title)}</div><div class="lsm pri">${esc(reachText(conv))}</div></div></div>${isDm && Calls.possible() ? `<button class="iconbtn on" data-act="call" data-a="${peer}" title="Call (over the internet)">${icon("call")}</button>` : ""}</div><div class="msgs" id="msgs">${list}</div>${UI.err ? `<div class="errline">${esc(UI.err)}</div>` : ""}<div class="composer">${comp}</div></div>`;
}

function reach(n) {
  const out = [];
  if (n.hops != null) out.push(n.hops === 0 ? "nearby" : `${n.hops} hops`);
  if (n.lastHeard > 0) out.push("heard " + time(n.lastHeard));
  if (n.mv != null) out.push((n.mv / 1000).toFixed(1) + " V");
  return out.join(" · ");
}
function contactRow(n) {
  const t = friendlyName(label(n.addr));
  const sub = [kindOf(n), hopsText(n.hops), n.lastHeard > 0 ? "heard " + time(n.lastHeard) : null].filter(Boolean).join(" · ");
  return `<div class="li" data-act="contact" data-a="${n.addr}" style="padding:8px 16px;min-height:64px">${avatar(avatarTitle(t), n.addr, 44)}<div class="grow col"><div class="sb ell">${esc(t)}</div><div class="bs mute ell">${esc(sub)}</div></div>${signalBars(snrOf(n.addr))}</div>`;
}
const NODE_FILTERS = ["All", "People", "Repeaters"];
// The Nodes place (Nodes.kt): a segment control Nodes | Pages.
function contactsScreen() {
  const seg = segmented(["Nodes", "Pages"], UI.seg, "seg");
  if (UI.seg === 1) return seg + pagesPage();
  const f = UI.filter.toLowerCase(), c = UI.nodeF;
  const list = Object.values(N.nodes).filter((n) => !f || label(n.addr).toLowerCase().includes(f) || n.addr.startsWith(f))
    .filter((n) => c === "All" || (c === "People" && kindOf(n) === "Person") || (c === "Repeaters" && kindOf(n) === "Repeater"))
    .sort((a, b) => (!!N.nick[b.addr] - !!N.nick[a.addr]) || b.lastHeard - a.lastHeard);
  const saved = list.filter((n) => N.nick[n.addr]), rest = list.filter((n) => !N.nick[n.addr]);
  const none = list.length ? "" : `<div class="bl mute" style="padding:24px">${f || c !== "All" ? "Nobody matches." : "Nobody heard yet. People show up when they announce themselves or write to you. Give someone a name to save them."}</div>`;
  return `${seg}<div class="field">${icon("search")}<input id="filter" placeholder="Search by name or address" value="${esc(UI.filter)}"></div>${chipRow(NODE_FILTERS, c, "nodeF")}<div class="scroll pb24" data-scroll="contacts">${f ? "" : `<div style="padding-top:4px">${group([grow("Announces", "Nodes and repeaters announcing themselves, live", "net\" data-p=\"ANNOUNCES", true)])}</div>`}${none}${saved.length ? slabel(`Saved (${saved.length})`) + saved.map(contactRow).join("") : ""}${rest.length ? slabel("Heard recently") + rest.map(contactRow).join("") : ""}</div>`;
}
function contactScreen(addr) {
  const n = N.nodes[addr], title = label(addr), fav = N.favUsers.includes(addr);
  const t = N.traces.find((x) => x.dest === addr);
  return `<div class="scroll"><div class="row"><button class="iconbtn on" data-act="back" style="margin:4px" title="Back">${icon("back")}</button><div class="grow"></div><button class="iconbtn" data-act="fav" data-a="${addr}" title="Favourite" style="color:${fav ? "#E7A94B" : "var(--on-surface-v)"}">${icon(fav ? "starFilled" : "star")}</button></div>
    <div class="big">${avatar(title, addr, 88)}<div class="hs b">${esc(title)}</div>${n?.name ? `<div class="bs mute">Announces as ~${esc(n.name)}</div>` : ""}<div class="bs pri">${esc((n && reach(n)) || "Not heard yet")}</div></div>
    <div class="actions"><button class="action" data-act="open" data-c="dm:${addr}">${icon("chatFilled")}<span class="ll">Message</span></button>${Calls.possible() ? `<button class="action" data-act="call" data-a="${addr}">${icon("call")}<span class="ll">Call</span></button>` : `<button class="action" data-act="trace" data-a="${addr}">${icon("route")}<span class="ll">Route</span></button>`}<button class="action" data-act="nick" data-a="${addr}">${icon("edit")}<span class="ll">Name</span></button></div>
    ${t ? gtitle("Route") + card2(`<div class="sb">${t.path.length} hops</div><div class="bs">Signal out: ${t.out.map((x) => x + " dB").join(" · ")}</div><div class="bs">Signal back: ${t.back.map((x) => x + " dB").join(" · ")}</div>`) : ""}
    ${n?.lat != null ? gtitle("Position (shared by them)") + card2(`${n.lat.toFixed(4)}, ${n.lon.toFixed(4)}`) : ""}
    ${safetyCard(addr)}
    ${gtitle("Address")}${card2(`<div class="bs mono">${addr}</div><div class="bs mute">Messages to this address are end-to-end encrypted. Short form: ${shortAddr(addr)}</div>`)}<div style="height:24px"></div></div>`;
}

// Safety number (Nodes.kt SafetyNumber), computed with the web client's own code.
const hexOf = (b) => [...b].map((x) => x.toString(16).padStart(2, "0")).join("");
function safetyCard(addr) {
  const theirs = N.keys[addr];
  let body;
  if (!N.myKey) body = `<div class="bs">The node has not reported its own key (older firmware?).</div>`;
  else if (!theirs) body = `<div class="bs">The contact's key is not known yet. Wait for an announce from it.</div>`;
  else {
    const key = hexOf(N.myKey) + ":" + hexOf(theirs);
    if (N.safety[key] === undefined) {
      N.safety[key] = null;
      Reuse.safetyNumber(N.myKey, theirs).then((n) => { N.safety[key] = n; render(); }).catch((e) => { N.safety[key] = "error: " + e.message; render(); });
    }
    const num = N.safety[key];
    const ver = N.verified[addr], ok = ver === hexOf(theirs), changed = ver && !ok;
    body = (changed ? `<div class="bs err">⚠ The contact's key has changed since you verified it. Compare the number again before you trust it.</div>` : "") +
      `<div class="bs mute">Compare these numbers with the ones on their screen, in person or on a call where you know their voice. If they are the same, nobody is in between.</div>` +
      (num && !num.startsWith("error") ? `<div class="safety">${num.match(/.{5}/g).map((g) => `<span>${g}</span>`).join("")}</div>` : `<div class="bs">${esc(num || "Computing…")}</div>`) +
      (ok ? `<div class="sb pri">✓ Verified</div>` : "") +
      `<button class="btn text" data-act="verify" data-a="${addr}">${ok ? "Remove verification" : "Mark as verified"}</button>`;
  }
  return gtitle("Safety number") + card2(body);
}

// ---------- Map (Map.kt): an offline grid, no tiles, no internet ----------
const NICE_KM = [0.05, 0.1, 0.2, 0.5, 1, 2, 5, 10, 20, 50, 100, 200, 500, 1000];
const MAP_FILTERS = ["All", "People", "Repeaters"];
const shareRadius = (p) => (p === 1 ? 10000 : p === 2 ? 1000 : 0);
const sharedHow = (p) => (p === 3 ? "Their exact position" : p === 2 ? "Roughly where they are (about 1 km)" : "Roughly where they are (about 10 km)");
const kmText = (km) => (km < 1 ? `${Math.floor(km * 1000)} m` : km === Math.floor(km) ? `${km} km` : `${km} km`);
function mapPoints() {
  const pts = [];
  const glat = N.stats[116], glon = N.stats[117], sh = N.sharing;
  if (glat != null && glon != null && (glat || glon)) pts.push({ id: "me", name: "You (GPS)", kind: "Person", lat: glat / 1e7, lon: glon / 1e7, value: "The radio's position" });
  else if (sh && (sh.lat || sh.lon)) pts.push({ id: "me", name: "You (phone)", kind: "Person", lat: sh.lat, lon: sh.lon, value: "This phone's position" });
  for (const n of Object.values(N.nodes)) {
    if (n.lat == null || n.lon == null) continue;
    const kind = kindOf(n);
    pts.push({ id: n.addr, name: friendlyName(label(n.addr)), kind, lat: n.lat, lon: n.lon, hops: n.hops, heard: n.lastHeard, value: kind === "Person" ? sharedHow(n.prec) : "", radiusM: shareRadius(n.prec) });
  }
  if (UI.mapAprs && N.aprs && N.aprs.on) for (const a of N.aprs.stations) pts.push({ id: "aprs:" + a.call, name: a.call, kind: "APRS", lat: a.lat, lon: a.lon, aprs: a });
  return pts;
}
function makeView(points, w, h) {
  if (!points.length) return { lat0: 56.2, lon0: 10.4, kmPerPx: 420 / w, step: 50 };
  const la = points.map((p) => p.lat), lo = points.map((p) => p.lon);
  const lat0 = (Math.min(...la) + Math.max(...la)) / 2, lon0 = (Math.min(...lo) + Math.max(...lo)) / 2;
  const kx = 111.32 * Math.cos((lat0 * Math.PI) / 180);
  const spanX = Math.max((Math.max(...lo) - Math.min(...lo)) * kx, 2) * 1.4;
  const spanY = Math.max((Math.max(...la) - Math.min(...la)) * 110.57, (2 * h) / w) * 1.4;
  const kmPerPx = Math.max(spanX / w, spanY / h);
  const step = NICE_KM.find((s) => (kmPerPx * w) / s <= 8) ?? NICE_KM.at(-1);
  return { lat0, lon0, kmPerPx, step };
}
function mapShown(p) { return p.kind === "APRS" || UI.mapF === "All" || (UI.mapF === "People" && p.kind === "Person") || (UI.mapF === "Repeaters" && p.kind === "Repeater"); }
function mapScreen() {
  const all = mapPoints(), shown = all.filter(mapShown), sel = all.find((p) => p.id === UI.mapSel);
  const noPos = Object.values(N.nodes).filter((n) => n.lat == null).length;
  let below = "";
  if (sel) below += pointCard(sel);
  else if (!all.length) below += `<div class="col" style="padding:8px 24px;gap:4px"><div class="sb">No node shares a position yet</div><div class="bm mute">A node shows up here when it shares where it is (under Name and position). Nothing is guessed.</div></div>`;
  else if (!shown.length) below += `<div class="bm mute" style="padding:8px 24px">Nothing in this filter shares a position.</div>`;
  else below += `<div class="bm mute" style="padding:6px 24px">Tap a point to see who it is and how well you hear it.</div>`;
  if (!sel && (UI.mapF === "People" || !all.some((p) => p.kind === "Person" && p.id !== "me"))) below += `<div class="bs mute" style="padding:2px 24px">Friends show here when they share their position. Each friend chooses how exactly: precise, about 1 km (a circle) or about 10 km. Under Name and position you choose the same for yourself.</div>`;
  const leg = (cls, st, t) => `<span class="lg"><i class="${cls}" style="${st}"></i>${t}</span>`;
  below += `<div class="legend">${leg("rnd", "background:var(--on-surface-v)", "Person")}${leg("", "background:var(--primary)", "Repeater")}${leg("rnd", "background:var(--outline)", "Node")}${UI.mapAprs && N.aprs && N.aprs.on ? leg("", "background:#8e24aa;transform:rotate(45deg) scale(.8)", "APRS station") : ""}</div>`;
  if (all.length && noPos > 0) below += `<div class="bs mute" style="padding:0 24px">${noPos === 1 ? "1 node has not shared a position and is not drawn." : `${noPos} nodes have not shared a position and are not drawn.`}</div>`;
  const aprsChip = N.aprs && N.aprs.on ? `<div class="chips" style="padding-top:0"><button class="chip${UI.mapAprs ? " sel" : ""}" data-act="mapAprs">APRS</button></div>` : "";
  return `${chipRow(MAP_FILTERS, UI.mapF, "mapF")}${aprsChip}<div class="mapbox" id="mapbox"></div><div class="mapbelow">${below}</div>`;
}
function pointCard(p) {
  if (p.kind === "APRS") {
    const a = p.aprs, age = a.age_s < 90 ? `${a.age_s} s ago` : a.age_s < 5400 ? `${Math.round(a.age_s / 60)} min ago` : `${Math.round(a.age_s / 3600)} h ago`;
    return `<div class="pcard"><div class="row" style="gap:12px"><svg width="44" height="44" viewBox="0 0 44 44"><path d="M22 4 40 22 22 40 4 22Z" fill="#8e24aa"/></svg><div class="grow col"><div class="sb ell">${esc(a.call)}</div><div class="bs mute ell">${esc(a.comment || "APRS station")}</div><div class="bs mute ell">Heard ${esc(age)} · via ${a.via === "vhf" ? "VHF radio" : "APRS-IS (internet)"}</div></div></div></div>`;
  }
  const own = p.id === "me";
  const sub = own ? p.value : [p.kind, hopsText(p.hops), p.heard > 0 ? "heard " + time(p.heard) : null].filter(Boolean).join(" · ");
  const snr = own ? null : snrOf(p.id);
  const btns = own ? "" : p.kind === "Person"
    ? `<button class="btn" data-act="open" data-c="dm:${p.id}">Message</button><button class="btn outlined" data-act="contact" data-a="${p.id}">Open</button>`
    : `<button class="btn" data-act="contact" data-a="${p.id}">Open</button>`;
  return `<div class="pcard"><div class="row" style="gap:12px">${avatar(own ? "You" : p.name, p.id, 44)}<div class="grow col"><div class="sb ell">${esc(p.name)}</div><div class="bs mute ell">${esc(sub)}</div>${!own && p.kind === "Person" && p.value ? `<div class="bs pri">${esc(p.value)}</div>` : ""}</div>${snr != null ? signalBars(snr) : ""}</div>${btns ? `<div class="row" style="gap:8px">${btns}</div>` : ""}</div>`;
}
function drawMap() {
  const box = $("#mapbox");
  if (!box) return;
  const w = box.clientWidth, h = box.clientHeight;
  if (w < 10 || h < 10) return;
  const all = mapPoints(), v = makeView(all, w, h);
  const kx = 111.32 * Math.cos((v.lat0 * Math.PI) / 180);
  const X = (lon) => w / 2 + ((lon - v.lon0) * kx) / v.kmPerPx, Y = (lat) => h / 2 - ((lat - v.lat0) * 110.57) / v.kmPerPx;
  let s = `<svg width="${w}" height="${h}" viewBox="0 0 ${w} ${h}"><rect width="${w}" height="${h}" fill="transparent" data-act="mapSel" data-id=""/>`;
  const stepPx = v.step / v.kmPerPx;
  if (stepPx > 4) {
    const pm = (a, m) => ((a % m) + m) % m;
    const offX = pm(v.lon0 * kx, v.step) / v.kmPerPx, offY = pm(v.lat0 * 110.57, v.step) / v.kmPerPx;
    for (let x = (((w / 2 - offX) % stepPx) + stepPx) % stepPx; x < w; x += stepPx) s += `<line x1="${x}" y1="0" x2="${x}" y2="${h}" style="stroke:var(--outline-v)" stroke-width="1"/>`;
    for (let y = (((h / 2 + offY) % stepPx) + stepPx) % stepPx; y < h; y += stepPx) s += `<line x1="0" y1="${y}" x2="${w}" y2="${y}" style="stroke:var(--outline-v)" stroke-width="1"/>`;
  }
  s += `<text x="8" y="${h - 8}" font-size="10" style="fill:var(--on-surface-v)">Offline grid · 1 square ≈ ${kmText(v.step)}</text>`;
  for (const p of all) {
    if (!(p.radiusM > 0) || !mapShown(p)) continue;
    const rr = p.radiusM / (v.kmPerPx * 1000);
    if (rr < 9) continue;
    const c = avatarColor(p.id);
    s += `<circle cx="${X(p.lon)}" cy="${Y(p.lat)}" r="${rr}" fill="${c}" fill-opacity=".12" stroke="${c}" stroke-opacity=".55" stroke-width="1.5" stroke-dasharray="10 8"/>`;
  }
  const taken = [];
  for (const p of all.slice().sort((a, b) => (a.id === UI.mapSel) - (b.id === UI.mapSel))) {
    const on = mapShown(p), cx = X(p.lon), cy = Y(p.lat), a = on ? 1 : 0.18, r = 7 + (p.id === UI.mapSel ? 3 : 0);
    if (p.kind === "APRS") s += `<path d="M${cx} ${cy - r - 2}L${cx + r + 2} ${cy}L${cx} ${cy + r + 2}L${cx - r - 2} ${cy}Z" fill="#8e24aa" opacity="${a}"/>`;
    else if (p.kind === "Person") s += `<circle cx="${cx}" cy="${cy}" r="${r}" fill="${avatarColor(p.id)}" opacity="${a}"/>`;
    else if (p.kind === "Repeater") s += `<rect x="${cx - r}" y="${cy - r}" width="${2 * r}" height="${2 * r}" rx="3" style="fill:var(--primary)" opacity="${a}"/>`;
    else s += `<circle cx="${cx}" cy="${cy}" r="${r}" style="fill:var(--outline)" opacity="${a}"/>`;
    if (p.id === UI.mapSel) s += `<circle cx="${cx}" cy="${cy}" r="${r + 8}" fill="none" style="stroke:var(--primary)" stroke-width="2"/>`;
    if (on) {
      const name = p.name.slice(0, 14), tw = name.length * 6.4 + 2, x0 = cx + r + 5, flip = w - x0 - 4 < tw;
      const bx = flip ? cx - r - 5 - tw : x0, by = cy - 8;
      if (p.id === UI.mapSel || !taken.some((t) => bx < t[0] + t[2] + 2 && bx + tw + 2 > t[0] && by < t[1] + t[3] + 2 && by + 16 + 2 > t[1])) {
        taken.push([bx, by, tw, 16]);
        s += `<text x="${bx}" y="${cy + 4}" font-size="11" font-weight="600" style="fill:var(--on-surface)">${esc(name)}</text>`;
      }
    }
    if (on) s += `<circle cx="${cx}" cy="${cy}" r="20" fill="transparent" data-act="mapSel" data-id="${esc(p.id)}"/>`;
  }
  box.innerHTML = s + "</svg>";
}

// ---------- Mesh (Network.kt): one honest sentence, then only the tiles that apply ----------
const ROLE_PLAIN = ["Client: passes nothing on", "Repeater: passes messages on", "Relay: passes on and carries messages", "Anchor: repeater that also splits long routes", "Auto: relay when no repeater is near"];
function plainRows(s, airtime) {
  const rows = [], signalWord = (x) => (x >= 0 ? "Good" : x >= -7 ? "Fair" : "Weak");
  if (s[7] != null) rows.push(["Works as", ROLE_PLAIN[s[7]] ?? `${s[7]}`]);
  if (s[1] != null) rows.push(["Running for", formatStat(1, s[1])]);
  if (s[35] != null) rows.push(["Last signal received", `${signalWord(s[35])} (${s[35]} dB)`]);
  if (airtime && s[41] != null) rows.push(["Airtime used, last hour", formatStat(41, s[41])]);
  if (s[83] != null) rows.push(["Radios heard directly", `${s[83]}`]);
  if (s[13] != null && s[7] !== 0) rows.push(["Packets passed on", `${s[13]}`]);
  if (s[86] != null) rows.push(["Chip temperature", formatStat(86, s[86])]);
  if (s[90] > 0) rows.push(["Restarts after a crash", `${s[90]}`]);
  if (s[118] > 0) rows.push(["Radio change on trial", `${Math.floor(s[118] / 60)} min ${s[118] % 60} s left to confirm`]);
  return rows;
}
function batteryCard(s) {
  const mv = s[49] || 0, radio = MODE === "BLE";
  let inner;
  if (mv > 0) {
    const pct = s[85], ext = s[82] === 1, low = (pct ?? 100) < 20 && !ext;
    inner = `<div class="hm b" style="font-size:28px">${esc([pct != null ? pct + " %" : null, (mv / 1000).toFixed(2) + " V", ext ? "charging or on USB power" : null].filter(Boolean).join("  ·  "))}</div><div class="pbar" style="height:14px;border-radius:7px"><i style="width:${Math.max(3, Math.min(100, pct ?? 0))}%;background:${low ? "var(--error)" : "var(--primary)"}"></i></div>${low ? `<div class="bm err">The battery is low. Charge the radio soon.</div>` : ""}`;
  } else if (!radio) return "";
  else if (82 in s) inner = `<div class="bs mute">No battery reading from this radio. The battery must be connected to the radio board's own battery pads.</div>`;
  else inner = `<div class="bs mute">The battery has not been received yet. Press Fetch again.</div>`;
  return card2(`<div class="sb">${radio ? "Radio battery" : "Battery of the connected radio"}</div>${inner}`);
}
function networkScreen() {
  const s = N.stats, hasRadio = HAS_RADIO, online = true, off = !N.alive;
  const near = hasRadio ? s[83] || 0 : 0, links = s[5] || 0;
  const role = s[7] != null ? (Names.ROLES[s[7]] || "").toLowerCase() : null;
  let headline, color;
  if (off) [headline, color] = ["No connection", "var(--amber)"];
  else if (near === 0 && links === 0) [headline, color] = ["Connected, nobody in reach yet", "var(--amber)"];
  else if (links > 0 && !hasRadio) [headline, color] = ["Online, no radio in use", "var(--primary)"];
  else if (links > 0 && near === 0) [headline, color] = ["Online, no radio heard", "var(--primary)"];
  else if (links > 0) [headline, color] = ["Online, radios nearby", "var(--primary)"];
  else [headline, color] = ["Radios nearby, no internet link", "var(--primary)"];
  let story;
  if (off) story = (hasRadio ? "The phone has no internet." : "The phone has no internet and no radio.") + " Messages you write wait and go out when you are back online.";
  else {
    const b = [];
    if (links > 0) b.push(`You reach others over the internet (${plural(links, "link")})`);
    if (near > 0) b.push(`${plural(near, "radio")} heard nearby over LoRa`);
    else if (hasRadio) b.push("No radio heard nearby yet");
    if (!hasRadio) b.push("LoRa is not used. Add a radio to reach people nearby without internet");
    if (links === 0 && near === 0) b.push("No internet link and no radio heard yet. Messages wait and go when someone is in reach");
    if (UI.advanced && role) b.push(`This node works as ${role}`);
    story = b.join(". ") + ".";
  }
  const have = N.alive && Object.keys(s).length > 0;
  const tile = (t, v, sub) => `<div class="tile"><div class="lm mute">${esc(t)}</div><div class="tl sb ell">${esc(v)}</div><div class="lsm mute">${esc(sub)}</div></div>`;
  const tiles = [tile("Post office", `${s[61] || 0} kept`, s[60] > 0 ? `for ${plural(s[60], "person", "people")}` : "mail for people away")];
  if (links > 0) tiles.push(tile("Backbone", plural(links, "link"), s[72] != null ? `${s[72]} DHT contacts` : "internet links"));
  if ((s[96] || 0) > 0 || role === "relay") tiles.push(tile("Carrying", `${s[96] || 0}`, "messages for others"));
  if (hasRadio) tiles.push(tile("Radio", near > 0 ? plural(near, "radio") : "none heard", "nearby over LoRa"));
  const permille = s[41] || 0;
  const airtime = have && hasRadio ? card2(`<div class="row"><div class="grow sb">Airtime, last hour</div><div class="ll mute">${esc(formatStat(41, permille))} of 10 %</div></div><div class="pbar"><i style="width:${Math.max(0, Math.min(1, permille / 100)) * 100}%;background:${permille > 80 ? "var(--amber)" : "var(--primary)"}"></i></div><div class="bs mute">The legal limit is 10 %. Nothing is sent when the limit is reached.</div>`) : "";
  const short = have && hasRadio ? plainRows(s, false) : [];
  const inShort = short.length ? card2(`<div class="sb">In short</div>${short.map(([l, v]) => `<div class="row" style="gap:12px"><div class="grow bm">${esc(l)}</div><div class="grow bm md">${esc(v)}</div></div>`).join("")}`) : "";
  const bbs = N.backbones.length ? gtitle("Backbones") + group(N.backbones.map((b, i) => grow(b.name.replace(/^tcp (out|in) /, "").replace(/:[^:]*$/, ""), (b.flags & 1 ? "server" : "host") + (b.flags & 4 ? " · post office" : "") + (b.flags & 8 ? " · relay" : ""), "noop", i === N.backbones.length - 1))) : "";
  const details = [grow("Neighbours and routes", "Who you hear, and how well", "net\" data-p=\"NEIGHBOURS", false), grow("Alerts", N.alerts.length ? `${N.alerts.length} received` : "None received", "net\" data-p=\"ALERTS", !UI.advanced)];
  if (UI.advanced) details.push(grow("All numbers", "Every counter the node keeps", "net\" data-p=\"NUMBERS"), grow("Log", "What happened, live", "net\" data-p=\"LOG", true));
  const btns = `<div class="row" style="gap:10px;flex-wrap:wrap;padding-top:6px"><button class="btn tonal" data-act="announce">Announce now</button>${!hasRadio ? `<button class="btn outlined" data-act="sheet">Add a radio</button>` : ""}</div>`;
  return `<div class="scroll pb24 meshcol" data-scroll="net">${card2(`<div class="row"><span class="dot" style="background:${color}"></span><span class="tm sb" style="margin-left:8px">${esc(headline)}</span></div><div class="bm mute">${esc(story)}</div>${btns}`)}${airtime}${have ? batteryCard(s) : ""}${inShort}${have ? `<div class="tiles">${tiles.join("")}</div>` : ""}${N.person?.state === PersonState.MEMBER ? `<button class="btn text" style="align-self:flex-start;margin:0 12px;height:48px" data-act="sync">Sync now</button>` : ""}${bbs}${gtitle("Details")}${group(details)}</div>`;
}
const NET_TITLES = { BACKBONE: "Backbone", ALERTS: "Alerts", NEIGHBOURS: "Neighbours and routes", NUMBERS: "All numbers", LOG: "Log", ANNOUNCES: "Announces" };
function netPage(p) {
  if (p === "NEIGHBOURS") {
    if (!N.neighbors.length) return hint("No radios heard directly yet.") + hint("Trace a route from a contact's page.");
    const rows = [...N.neighbors].sort((a, b) => b.snr - a.snr).map((n, i, all) => {
      const addr = Object.keys(N.nodes).find((a) => a.startsWith(n.prefix));
      const t = addr ? label(addr) : n.prefix;
      return `<div class="row" style="padding:10px 14px;gap:12px">${avatar(t, addr || n.prefix, 36)}<div class="grow col"><div class="md">${esc(t)}</div><div class="bs mute">Signal ${n.snr} dB · ${n.rssi} dBm · heard ${n.count}×</div></div></div>${i < all.length - 1 ? '<div class="hdiv"></div>' : ""}`;
    });
    return group(rows) + hint("Trace a route from a contact's page.");
  }
  if (p === "NUMBERS") {
    const keys = Object.keys(N.stats).map(Number);
    if (!keys.length) return hint("No numbers yet.");
    let out = "";
    for (const g of STAT_GROUPS.concat("Other")) {
      const ks = keys.filter((k) => (STATS[k]?.group || "Other") === g).sort((a, b) => a - b);
      if (!ks.length) continue;
      out += gtitle(g) + group(ks.map((k) => `<div class="kv"><span>${esc(STATS[k]?.label || "Key " + k)}</span><span>${esc(formatStat(k, N.stats[k]))}</span></div>`));
    }
    return out + '<div style="height:16px"></div>';
  }
  if (p === "LOG") return `<div style="padding:16px">${N.log.slice().reverse().map((l) => `<div class="bs" style="padding:1px 0">${esc(l)}</div>`).join("")}</div>`;
  if (p === "ALERTS") return hint("Alerts are signed by trusted issuers and checked by maarse-host (the phone node or your computer). A radio alone does not check them yet.") + (N.alerts.length ? N.alerts.slice().reverse().map((a) => alertCard(a)).join("") : hint("No alerts received."));
  if (p === "ANNOUNCES") return announcesPage();
  return "";
}
function ago(ms) { const s = Math.floor(ms / 1000); return s < 60 ? `${s} s ago` : s < 3600 ? `${Math.floor(s / 60)} min ago` : `${Math.floor(s / 3600)} h ago`; }
function announcesPage() {
  const q = UI.annQuery.trim().toLowerCase(), now = Date.now();
  const match = (a) => !q || label(a).toLowerCase().includes(q) || a.startsWith(q);
  const live = N.announces.filter((a) => match(a[0])).slice(0, 100);
  const favs = N.favUsers.filter(match);
  const line = (addr, sub) => `<div class="row" style="padding:6px 16px 6px 4px;gap:8px;cursor:pointer" data-act="contact" data-a="${addr}"><button class="iconbtn" data-act="fav" data-a="${addr}" style="color:${N.favUsers.includes(addr) ? "#E7A94B" : "var(--on-surface-v)"}">${icon(N.favUsers.includes(addr) ? "starFilled" : "star")}</button>${avatar(label(addr), addr)}<div class="grow col"><div class="sb">${esc(label(addr))}</div><div class="bs mute">${esc(sub)}</div></div></div>`;
  const rows = live.map(([addr, hops, at]) => line(addr, [hops === 0 ? "direct" : `${hops} hop${hops === 1 ? "" : "s"}`, N.nodes[addr]?.lat != null ? "shares position" : "", Pages.sharing.has(addr) ? "has pages" : "", ago(now - at)].filter(Boolean).join(" · ")));
  return `<div style="border-bottom:1px solid var(--outline-v);display:flex"><div class="ts pri" style="flex:1;text-align:center;padding:14px 0 12px;border-bottom:3px solid var(--primary);margin:0 60px">Nodes and repeaters</div></div><div class="field" style="margin:8px 16px">${icon("search")}<input id="annq" placeholder="Search nodes and repeaters by name or address" value="${esc(UI.annQuery)}"></div>
    ${!favs.length && !live.length ? hint(q ? "Nobody matches." : "No announces yet. They come in while you are connected; nodes announce themselves every few minutes.") : ""}${favs.length ? gtitle("Favourites") + favs.map((a) => line(a, "favourite")).join("") + gtitle("Latest announces") : ""}${rows.join("")}`;
}

const connSummary = () => `${modeName(MODE)} · ${N.alive ? "online" : "no connection"}${MODE === "PHONE" && N.stats[5] != null ? ` · ${plural(N.stats[5], "internet link")}` : ""}`;
function profileCard() {
  const me = N.me, p = N.person;
  const n = p?.state === PersonState.MEMBER ? p.devices.filter((d) => !d[1]).length : 0;
  const line2 = UI.advanced ? (p?.state === PersonState.MEMBER ? `Account ${p.person.slice(0, 8)}…` : me ? `Address ${me.addr.slice(0, 8)}…` : "Not connected") : null;
  return `<div class="profile" data-act="page" data-p="NODE">${avatar(avatarTitle(me?.name || "?"), me?.addr || "me", 56)}<div class="grow col" style="gap:2px"><div class="tm sb ell">${esc(me?.name || "No name yet")}</div>${line2 ? `<div class="bs mute ell">${esc(line2)}</div>` : ""}${n ? `<div class="bs mute">${n === 1 ? "1 device" : n + " devices"}</div>` : ""}</div>${icon("chevron", 24, "chev")}</div>`;
}
const acctSub = () => { const p = N.person; return p?.state === PersonState.MEMBER ? (p.master ? "This is the master device · backup, add devices" : "Linked to your account") : p?.state === PersonState.AWAITING ? "Waiting to be linked" : "One address for your phone, PC and more"; };
const roleSummary = () => { const r = N.stats[7]; return r != null ? (Names.ROLES[r] || "?") + (N.radio ? ` · ${(N.radio.freq / 1e6).toFixed(3)} MHz` : "") : "How this node helps others"; };
// Settings (Me.kt): Simple by default, Advanced from the menu at the top.
function meScreen() {
  const me = N.me, host = MODE === "PHONE" || MODE === "REMOTE", hostPage = MODE === "PHONE" || MODE === "SERVER", ok = N.alive;
  const ver = hint("Må:rse (simulated) · node " + (NODE_LABEL || "?"));
  if (!UI.advanced) {
    const status = ok
      ? `<div class="statuscard" style="background:var(--primary-c)"><div class="tm b">All good</div><div class="bl">${esc(connSummary())}</div></div>`
      : `<div class="statuscard" style="background:var(--tertiary-c);color:var(--on-tertiary-c)"><div class="tm b">One thing needs you</div><div class="bl">${esc(N.offlineWhy || "No connection")}</div><button class="btn" style="width:100%;height:48px;margin-top:6px" data-act="sheet">Connect</button></div>`;
    return `<div class="scroll pb24" data-scroll="me">${profileCard()}${status}${gtitle("Må:rse")}${group([grow("Your radio and connection", connSummary(), "sheet", false, lead("wifi")), grow("Your name", me?.name || "No name yet", "page\" data-p=\"NODE", true, lead("person"))])}${gtitle("My devices")}${group([grow("Phone, computer and radio", "Link another device, or remove one", "page\" data-p=\"ACCOUNT", true, lead("computer"))])}${gtitle("Messages and sound")}${group([grow("Notifications and sounds", "Direct messages, channels, alerts", "page\" data-p=\"APP", true, lead("bell"))])}<button class="more" data-act="adv" data-v="1">Need more control? Show all settings</button>${ver}</div>`;
  }
  const sh = N.sharing;
  const posSub = !sh ? "What your announces share" : sh.prec === 0 ? "Position not shared" : "Position shared: " + (PRECISION[sh.prec] || "").toLowerCase();
  const mm = [];
  if (host) mm.push(grow("Account and devices", acctSub(), "page\" data-p=\"ACCOUNT", false, lead("person")));
  mm.push(grow("How this phone connects", connSummary(), "sheet", !hostPage, lead("wifi")));
  if (hostPage) mm.push(grow("Internet and sharing", "Backbone, peers, mail for others, keys", "page\" data-p=\"HOST", true, lead("dns")));
  return `<div class="scroll pb24" data-scroll="me">${profileCard()}${gtitle("Må:rse")}${group(mm)}${gtitle("My radio")}${group([grow("Name and position", posSub, "page\" data-p=\"NODE", false, lead("pin")), grow("Role, frequency and regions", roleSummary(), "page\" data-p=\"RADIO", true, lead("tune"))])}${gtitle("Notifications")}${group([grow("Notifications and sounds", "Direct messages, channels, alerts", "page\" data-p=\"APP", true, lead("bell"))])}${gtitle("Tools")}${group([grow("Traffic and debugging", "Which way packets go, and why", "page\" data-p=\"TRAFFIC", true, lead("timeline"))])}${ver}</div>`;
}
// The menu at the top of Settings (the three dots): Simple or Advanced (Me.kt SettingsViewMenu).
function settingsMenu() {
  const it = (adv, t, s) => `<div class="mitem" data-act="adv" data-v="${adv ? 1 : 0}"><span class="mck">${UI.advanced === adv ? icon("check", 24) : ""}</span><div class="col"><div class="sb">${t}</div><div class="bs mute">${s}</div></div></div>`;
  return `<button class="iconbtn on" data-act="menu" title="More options">${icon("more")}</button>${UI.menu ? `<div class="menuscrim" data-act="menu"></div><div class="menu"><div class="ll pri" style="padding:8px 16px">Settings view</div>${it(false, "Simple", "A few settings, guided")}${it(true, "Advanced", "Every setting")}</div>` : ""}`;
}
const switchRow = (t, sub, act, on, last) => `<div class="gr" data-act="${act}"><div class="grow col" style="gap:2px"><div class="bl">${esc(t)}</div><div class="bs mute">${esc(sub)}</div></div><span class="sw${on ? " on" : ""}"></span></div>${last ? "" : '<div class="div"></div>'}`;
const ME_TITLES = { ACCOUNT: "Account and devices", NODE: "Name and position", RADIO: "Role and regions", APP: "Notifications and sounds", CONNECTION: "All connection options", HOST: "Internet and sharing", TRAFFIC: "Traffic and debugging" };
const notSimFor = (word) => N.notSim.find((t) => t.toLowerCase().includes(word));
function mePage(p) {
  const me = N.me;
  if ((p === "ACCOUNT" || p === "NODE" || p === "RADIO") && !me) return hint("Connect first.");
  if (p === "ACCOUNT") {
    let out = `<div class="sect">Account (linked devices)</div>`;
    const ns = notSimFor("linked devices");
    if (!N.person && !ns) out += hint("Fetching…");
    else if (!N.person || N.person.state === PersonState.NONE) {
      out += hint("With an account, friends write to one address and the message reaches all your devices (phone, PC …). Your sent messages show on all of them too.") +
        `<div class="col" style="gap:8px;padding:8px 16px;align-items:flex-start"><button class="btn" data-act="person" data-op="${PersonOp.CREATE}">Create an account (this is the master device)</button><button class="btn outlined" data-act="person" data-op="${PersonOp.AWAIT_LINK}">Link this device to my account</button></div>` + `<div class="col" style="gap:8px;padding:8px 16px"><div class="ll">Restore an account from the 24 words</div><div class="ofield"><input id="pwords" placeholder="The 24 words, separated by spaces"></div><button class="btn text" style="align-self:flex-start" data-act="restore">Restore (this becomes the master device)</button></div>`;
    } else if (N.person.state === PersonState.AWAITING) {
      out += hint("This device is waiting to be linked (10 minutes). On your master device, open Account → Add device and enter this address:") + card2(`<div class="mono">${me.addr}</div><div class="sb">Check words: ${esc(N.person.words)}</div>`) + `<div style="padding:4px 16px"><button class="btn text" data-act="person" data-op="${PersonOp.CANCEL}">Stop waiting</button></div>`;
    } else {
      const P = N.person;
      if (N.phrase) out += `<div class="card2" style="margin:8px 16px;padding:12px;border:1px solid var(--outline);border-radius:12px"><div class="sb">Write down these 24 words — shown only now</div><div class="mono" style="margin:6px 0">${esc(N.phrase)}</div><button class="btn text" data-act="phraseDone">I have written them down</button></div>`;
      out += hint("Your account address — give this to friends:") + card2(`<div class="mono">${P.person}</div><div class="bs mute">${P.master ? `This is the master device (device ${P.index}).` : `This is device ${P.index}.`}</div>`) +
        `<div class="btnrow" style="padding:4px 16px"><button class="btn outlined" data-act="person" data-op="${PersonOp.SYNC}">Sync now</button></div>` +
        `<div class="ll" style="padding:8px 16px 0">Devices</div>` +
        P.devices.map(([d, rev]) => `<div class="li">${avatar(shortAddr(d), d, 36)}<div class="grow">${shortAddr(d)}${N.nodes[d]?.name ? " · ~" + esc(N.nodes[d].name) : ""}${d === me.addr ? " · this device" : ""}${rev ? " · removed" : ""}</div>${P.master && !rev && d !== me.addr ? `<button class="btn text" data-act="removeDev" data-a="${d}">Remove</button>` : ""}</div>`).join("");
      if (P.master) {
        out += UI.adding
          ? `<div class="col" style="gap:8px;padding:8px 16px">${hint("On the new device: Settings → Account → \"Link this device to my account\". Enter the address it shows:")}<div class="ofield"><input id="linkaddr" placeholder="The new device's address (32 characters)" maxlength="32"></div><div class="btnrow"><button class="btn" data-act="linkDev">Link</button><button class="btn text" data-act="addCancel">Cancel</button></div></div>`
          : `<div style="padding:4px 16px"><button class="btn outlined" data-act="addDev">Add device</button></div>`;
      } else out += hint("Devices are added on the master device.");
      out += `<div style="padding:4px 8px"><button class="btn text" data-act="person" data-op="${PersonOp.LEAVE}">Remove this device from the account</button></div>`;
    }
    if (N.lastError) out += `<div class="err" style="padding:0 16px">${esc(N.lastError)}</div>`;
    return out;
  }
  if (p === "NODE") {
    const sh = N.sharing, ns = notSimFor("node settings");
    return gtitle("Your name") + card2(`<div class="bs mute">Shown to others as ~name next to your address. Anyone can pick any name, so it is a hint, not a proof.</div><div class="row" style="gap:4px"><div class="ofield grow"><label>Name</label><input id="myname" maxlength="24" value="${esc(UI.myname ?? me.name ?? "")}"></div><button class="btn text" data-act="saveName">Save</button></div>`) +
      gtitle("Share my position") + card2(`<div class="bs mute">Put your position in your announces, so others see you on their map. Rounded unless you choose Precise. Uses the phone's location.</div>${sh ? PRECISION.map((t, i) => `<div class="row" data-act="prec" data-i="${i}" style="cursor:pointer"><span class="radio${sh.prec === i ? " on" : ""}"></span>${esc(t)}</div>`).join("") + `<div class="row"><div class="grow col"><div>Share battery and uptime</div><div class="bs mute">Helps others see if a node is healthy.</div></div><span class="sw${sh.telemetry ? " on" : ""}" data-act="tel"></span></div>` : ns ? `<div class="bs amb">${esc(ns)}</div>` : "<div>Fetching…</div>"}`) +
      `<button class="btn text" style="margin:8px 16px;align-self:flex-start" data-act="announce">Announce now (tell others who you are)</button>` + hint("Address: " + me.addr);
  }
  if (p === "RADIO") {
    const role = N.stats[7], ns = notSimFor("node settings");
    const roles = MODE === "BLE"
      ? `<div class="bs mute">Your radio's role. It decides whether the radio passes on messages for others.</div>` + Names.ROLES.map((r, i) => `<div class="optrow" data-act="role" data-i="${i}"><span class="radio${role === i ? " on" : ""}"></span><div class="col" style="padding-top:8px"><div class="sb">${r}</div><div class="bs mute">${esc(ROLE_HELP[i])}</div></div></div>`).join("") + `<div class="bs">Tip: a radio you carry around → Auto. A radio on a roof or mast → Repeater. In a forest or at sea with no repeaters → Relay.</div>`
      : MODE === "PHONE" ? `<div class="bs mute">The phone node routes like a fixed node. Choose how:</div><div class="optrow"><span class="radio on"></span><div class="col" style="padding-top:8px"><div class="sb">Anchor (default)</div><div class="bs mute">Passes on messages, splits long paths and answers path requests on behalf of others. Best for a node on the internet.</div></div></div><div class="optrow"><span class="radio"></span><div class="col" style="padding-top:8px"><div class="sb">Repeater</div><div class="bs mute">Passes on messages, but does not split paths. Use it if your node is often offline.</div></div></div>`
      : `<div class="bs">You follow a host on another computer. Its role is set on that computer (Host settings there); a radio's role is set when you connect to the radio over Bluetooth.</div>`;
    const st = N.site, su = UI.site || {};
    const siteCard = gtitle("Site — for a fixed node") + card2(`<div class="bs mute">For a radio on a roof or mast. The node sends this in its announces, so maps and coverage pictures use the real antenna height, gain and power. Everything here is public: anyone can read it.</div>${st ? `
      <div class="row" style="gap:4px"><div class="ofield grow"><label>Antenna height, m</label><input id="siteH" inputmode="decimal" value="${esc(su.h ?? (st.heightDm ? (st.heightDm / 10).toString() : ""))}"></div><div class="ofield grow"><label>Antenna gain, dBi</label><input id="siteG" inputmode="decimal" value="${esc(su.g ?? (st.heightDm ? (st.gainHdb / 2).toString() : ""))}"></div></div>
      <div class="ofield"><label>Owner: name or call sign (and a contact, if you want it public)</label><input id="siteO" maxlength="40" value="${esc(su.o ?? st.owner ?? "")}"></div>
      ${st.heightDm && st.txDbm ? `<div class="bs">Transmit power ${st.txDbm} dBm (from the radio's settings).</div>` : ""}
      <div class="row"><button class="btn text" data-act="saveSite">Save</button>${st.heightDm ? `<button class="btn text" data-act="clearSite">Not a fixed node</button>` : ""}</div>` : ns ? `<div class="bs amb">${esc(ns)}</div>` : "<div>Fetching…</div>"}`);
    return gtitle("Role — how this node helps others") + card2(roles) + siteCard + gtitle("Regions") + card2(`<div class="bs mute">Channel messages marked with a region (e.g. #help@nordjylland) only travel where nodes have that region. Leave empty to get everything.</div><div class="row"><div class="ofield grow"><label>e.g. dk, nordjylland</label><input id="regions" value="${esc(UI.regions ?? N.regions?.names ?? "")}"></div><button class="btn text" data-act="saveRegions">Save</button></div>${!N.regions && ns ? `<div class="bs amb">${esc(ns)}</div>` : ""}`) +
      (N.radio ? gtitle("Radio") + card2(`<div class="md">${(N.radio.freq / 1e6).toFixed(3)} MHz · SF${N.radio.sf} · ${(N.radio.bw / 1e3).toFixed(1)} kHz · ${N.radio.power} dBm</div><div class="bs mute">All Må:rse radios use the same settings, so everyone hears everyone.</div>`) : "");
  }
  if (p === "APP") return gtitle("Notifications") + group([switchRow("Direct messages", "Notify when someone writes to you", "ntDm", UI.ntDm !== false, false), switchRow("Channel messages", "Notify about new messages in your channels", "ntCh", !!UI.ntCh, true)]) + hint("Alerts always notify. Severe, actual alerts use their own loud channel; change it in Android's notification settings.");
  if (p === "CONNECTION") return modeChooser() + hint("In the simulator the connection is set when the phone is added (internet and/or a LoRa radio).");
  if (p === "HOST") {
    const info = (t, sub, last) => `<div class="gr" style="cursor:default"><div class="grow col" style="gap:2px"><div class="bl">${esc(t)}</div><div class="bs mute">${esc(sub)}</div></div></div>${last ? "" : '<div class="div"></div>'}`;
    return hint("Settings for the host running on this phone. Saved in its settings.txt; the node restarts.") + hint("Simulator: the host settings (backbone, peers, post office) are the scenario's settings, so this page only shows them.") +
      gtitle("APRS (amateur radio)") + card2(`<div class="bm">APRS is off.</div>`) +
      group([info("Your call sign", "Not set. Your amateur radio call sign, for example OZ1ABC-7. APRS is for licensed radio amateurs."), info("APRS internet server", "Empty = APRS is off. host:port, for example rotate.aprs2.net:14580."), info("Channel for APRS messages", "Messages sent to your call sign appear in this channel.", true)]) +
      gtitle("Satellite link") + card2(`<div class="bm">Not in use.</div>`) +
      group([info("Satellite modem", "Leave empty if you have none. A satellite link is slow and costs money per message, so only urgent things cross it: alerts, direct messages and their acknowledgements. Files and channel chat never do.", true)]);
  }
  if (p === "TRAFFIC") {
    const on = !!UI.trafficOn;
    return group([switchRow("Show traffic", "Every packet in and out, which link it used, and why", "trafficOn", on, true)]) +
      hint("This host always records the traffic: every packet sent and received, which link it used and the reason for that choice, route searches, DHT lookups and what it is waiting for. It keeps no message text. This switch only shows it, here and as \"Show the route\" when you press and hold one of your own messages.") +
      (on ? `<div class="chips">${["Live", "Links and contacts", "Waiting for"].map((l, i) => `<button class="chip${i === 0 ? " sel" : ""}">${l}</button>`).join("")}<button class="chip">Save log</button></div><div class="field"><input id="trq" placeholder="Search (name, link, type, packet ID)" style="padding-left:16px"></div>${hint("0 of 0 events, newest first")}${hint("Simulator: the packet log is kept by maarse-host. The simulated node does not keep one, so the list stays empty here.")}` : "");
  }
  return "";
}
const ROLE_HELP = ["Does not forward. For a phone's radio in a town with repeaters.", "Forwards for others. For fixed nodes on a mast or roof.", "Forest mode: forwards and carries messages (store-carry-forward) where there are no repeaters.", "Repeater that splits long paths and answers on behalf of others.", "Handheld: becomes a relay by itself when no repeater has been heard for 2 minutes."];
function modeChooser() {
  const c = [["PHONE", "smartphone", "This phone is the node", "Recommended. Works over the internet; add your radio for LoRa. Your own address and account."],
    ["BLE", "router", "Through my radio only", "The radio over Bluetooth is the node. No internet needed; fewer features."],
    ["REMOTE", "computer", "My home computer", "Follow the maarse-host on your PC (on Wi-Fi or over VPN) with its access key."]];
  return `<div class="col" style="gap:8px;padding:0 16px">${c.map(([m, ic, t, s]) => `<div class="mode${MODE === m ? " on" : ""}"><div class="box">${icon(ic)}</div><div class="grow col" style="gap:3px"><div class="sb">${t}</div><div class="bs mute">${s}</div></div>${MODE === m ? `<span class="pri">${icon("check")}</span>` : ""}</div>`).join("")}</div>`;
}

function pagesPage() {
  const cur = Pages.cur();
  const c = cur ? Pages.cache.get(Pages.key(cur.addr, cur.path)) : null;
  const title = c ? Pages.title(c.markup) : "";
  const editing = UI.editingUrl || !cur;
  const bar = `<div class="bbar">${editing && cur ? `<button class="iconbtn on" data-act="pgCancel" title="Cancel">${icon("close")}</button>` : `<button class="iconbtn on" data-act="pgBack" title="Back">${icon("back")}</button>${!editing ? `<button class="iconbtn on" data-act="pgFwd" title="Forward" ${Pages.forward.length ? "" : "disabled"}>${icon("forward")}</button>` : ""}`}
    <div class="addr" data-act="pgEdit">${cur && !editing ? `<span class="rb ${Pages.overLora(cur.addr) ? "lora" : "net"}">${Pages.overLora(cur.addr) ? "LoRa" : "Net"}</span><div class="grow col"><div class="bm sb ell">${esc(title || Pages.url)}</div><div class="lsm mute ell">${esc(label(cur.addr) + (cur.path === "index" ? "" : " / " + cur.path))}</div></div>` : `<input id="pgurl" placeholder="maarse://address/path" value="${esc(UI.pgInput ?? Pages.url)}">`}</div>
    ${editing ? `<button class="iconbtn on" data-act="pgGo" title="Go">${icon("forward")}</button>` : Pages.loading ? `<button class="iconbtn on" data-act="pgHome" title="Stop">${icon("close")}</button>` : `<button class="iconbtn on" data-act="pgReload" title="Reload">${icon("refresh")}</button>`}
    ${!editing ? `${cur ? `<button class="iconbtn" data-act="pgFav" style="color:${Pages.favPages.includes(cur.addr) ? "#E7A94B" : "var(--on-surface-v)"}">${icon(Pages.favPages.includes(cur.addr) ? "starFilled" : "star")}</button>` : ""}<button class="iconbtn on" data-act="pgHome" title="Start page">${icon("home")}</button>` : ""}</div>`;
  let body;
  if (!cur) body = startPage();
  else if (!c) body = `<div class="col" style="padding:24px;gap:8px"><div class="bl">${esc(Pages.loading ? "Loading the page…" : Pages.status || "This page is not here yet.")}</div>${Pages.loading ? "" : `<button class="btn outlined" style="align-self:flex-start" data-act="pgReload">Try again</button>`}</div>`;
  else body = `<div class="pagebody">${Pages.status && !Pages.loading ? `<div class="bs err">${esc(Pages.status)}</div>` : ""}<div id="mu-slot"></div><div style="height:24px"></div></div>`;
  const st = !cur ? "" : Pages.loading ? `Loading from ${label(cur.addr)}…` : Pages.pageBytes > 0 ? `${Pages.overLora(cur.addr) ? "Over LoRa" : "Over the internet"} · ${Pages.pageBytes} bytes · fetched ${new Date(Pages.pageAt).toTimeString().slice(0, 5)}` : "";
  return `${bar}<div class="loadbar${Pages.loading ? " on" : ""}"><i></i></div><div class="hdiv"></div><div class="scroll" data-scroll="page">${body}</div>${st ? `<div class="pstatus">${esc(st)}</div>` : ""}`;
}
function startPage() {
  const q = (UI.pgQ || "").toLowerCase();
  const name = (a) => Pages.siteTitle(a) || (N.nodes[a]?.name ? "~" + N.nodes[a].name : a.slice(0, 8));
  const hit = (...t) => !q || t.some((x) => String(x).toLowerCase().includes(q));
  const server = (a) => `<div class="row" style="gap:12px;padding:6px 0;cursor:pointer" data-act="pgOpen" data-u="maarse://${a}/">${avatar(name(a), a)}<div class="grow col"><div class="sb">${esc(name(a))}</div><div class="lsm mute">maarse://${a.slice(0, 8)}…/</div></div></div>`;
  const favs = Pages.favPages.filter((a) => hit(name(a), a));
  const servers = [...Pages.sharing].filter((a) => !Pages.favPages.includes(a) && hit(name(a), a));
  const recent = Pages.recent.filter(([u, t]) => hit(t, u));
  return `<div class="col" style="padding:14px;gap:10px"><div class="ofield"><input id="pgq" placeholder="Search pages and page servers" value="${esc(UI.pgQ || "")}"></div>
    <div class="tm sb">Favourites</div>${favs.length ? favs.map(server).join("") : `<div class="bs mute">${q ? "No favourite matches." : "Star a page to keep it here."}</div>`}
    ${recent.length ? `<div class="tm sb">Recently visited</div>` + recent.map(([u, t]) => `<div class="col" style="padding:6px 0;cursor:pointer" data-act="pgOpen" data-u="${esc(u)}"><div class="md">${esc(t || u)}</div><div class="lsm mute ell">${esc(u)}</div></div>`).join("") : ""}
    <div class="tm sb">Page servers</div>${servers.length ? servers.map(server).join("") : `<div class="bs mute">${q ? "No page server matches." : "No page servers heard yet."}</div>`}
    <div class="bs mute">Or type an address in the bar above (maarse://&lt;32 hex characters&gt;/).</div></div>`;
}

function callOverlay() {
  const s = Calls.s;
  if (s.phase === "IDLE") return "";
  const name = label(s.peer);
  const rb = (ic, lbl, bg, act, small) => `<div class="rbtn"><button data-act="${act}" style="width:${small ? 56 : 72}px;height:${small ? 56 : 72}px;background:${bg};${bg.includes("sch") ? "color:var(--on-surface)" : ""}">${icon(ic)}</button><span class="lm">${lbl}</span></div>`;
  const secs = Math.floor((Date.now() - s.started) / 1000);
  const line = s.phase === "CALLING" ? "Calling…" : s.phase === "RINGING" ? "is calling you" : `${Math.floor(secs / 60)}:${String(secs % 60).padStart(2, "0")} · over the internet`;
  const btns = s.phase === "RINGING" ? `<div class="row" style="gap:64px">${rb("callEnd", "Reject", "#C0392B", "hangup")}${rb("call", "Answer", "#2F7D5B", "answer")}</div>`
    : `<div class="row" style="gap:32px">${s.phase === "ACTIVE" ? rb(s.muted ? "micOff" : "mic", s.muted ? "Unmute" : "Mute", s.muted ? "var(--primary)" : "var(--sch)", "mute", true) : ""}${rb("callEnd", "Hang up", "#C0392B", "hangup")}${s.phase === "ACTIVE" ? rb("volume", "Speaker", s.speaker ? "var(--primary)" : "var(--sch)", "speaker", true) : ""}</div>`;
  return `<div class="call"><div style="height:48px"></div>${avatar(name, s.peer, 120)}<div style="height:20px"></div><div class="hm b">${esc(name)}</div><div class="mute">${line}</div>${s.phase === "ACTIVE" ? `<div class="bs mute" style="padding-top:8px;text-align:center">Sound is not simulated: the call's signalling goes through the simulated network, audio does not.</div>` : ""}<div class="grow"></div>${btns}<div style="height:32px"></div></div>`;
}

function dialogHtml() {
  const d = UI.dialog;
  if (!d) return "";
  let inner = "";
  if (d.kind === "channel") inner = `<div class="tl">Join or create a channel</div><div class="ofield"><label>Channel name, e.g. public</label><input id="dlgCh"></div><div class="bs mute">Anyone who knows the name can read and post. A name nobody has used yet creates a new channel.</div><div class="acts"><button class="btn text" data-act="dlgClose">Cancel</button><button class="btn text" data-act="chOk">Join</button></div>`;
  if (d.kind === "link" || d.kind === "address") inner = `<div class="tl">${d.kind === "link" ? "Add someone from a link" : "Type an address"}</div><div class="ofield"><label>${d.kind === "link" ? "Their link" : "Their address (32 characters)"}</label><input id="dlgAddr"></div>${d.kind === "link" ? `<button class="btn outlined" style="height:48px" data-act="paste">Paste from the clipboard</button>` : ""}<div class="acts"><button class="btn text" data-act="dlgClose">Cancel</button><button class="btn text" data-act="addrOk">Open</button></div>`;
  if (d.kind === "nick") inner = `<div class="hs">Your name for ${shortAddr(d.addr)}</div><div class="ofield"><label>Only on this phone</label><input id="dlgNick" value="${esc(N.nick[d.addr] || "")}"></div><div class="acts"><button class="btn text" data-act="dlgClose">Cancel</button><button class="btn text" data-act="nickOk">Save</button></div>`;
  if (d.kind === "msg") {
    const m = N.msgs.find((x) => x.id === d.id);
    inner = `<div class="hs">${m.mine ? "Your message" : "Message"}</div><div class="col" style="gap:4px;align-items:flex-start">${m.file ? "" : `<button class="btn text" data-act="copyMsg">Copy text</button>`}${cancellable(m) ? `<button class="btn text" style="color:var(--error)" data-act="cancelMsg">Stop sending</button>` : ""}<button class="btn text" style="color:var(--error)" data-act="delMsg">Delete from this phone</button>${m.mine ? `<div class="bs">Already sent messages cannot be called back; this only removes your copy.</div>` : ""}</div><div class="acts"><button class="btn text" data-act="dlgClose">Close</button></div>`;
  }
  if (d.kind === "delchat") inner = `<div class="hs">Delete the chat with ${esc(convTitle(d.conv))}?</div><div class="bm mute">Removes it from this phone and your node's history. The other person keeps their copy.${d.conv.startsWith("ch:") ? " You stay in the channel." : " It comes back if they write again."}</div><div class="acts"><button class="btn text" data-act="dlgClose">Cancel</button><button class="btn text" style="color:var(--error)" data-act="delChatOk">Delete</button></div>`;
  if (d.kind === "pic") inner = `<div class="hs">This picture goes over LoRa</div><div class="bm">Pick how it is sent. Smaller arrives sooner and uses less air time.</div>${d.opts ? d.opts.map((o, i) => `<div class="row" style="gap:12px;padding:8px;border-radius:10px;background:var(--sc);cursor:pointer" data-act="picPick" data-i="${i}"><img src="${o.url}" style="width:72px;height:72px;object-fit:contain;border-radius:6px;background:#fff;${o.mime === "image/png" ? "image-rendering:pixelated" : ""}"><div class="grow col"><div class="sb">${o.title}</div><div class="bs">${(o.data.length / 1024).toFixed(1)} KB · about ${Math.round(o.data.length * 8 / 1000 * 1.6)} s</div><div class="bs mute">${o.sub}</div></div></div>`).join("") : `<div class="mute">Making the small versions…</div>`}<div class="acts"><button class="btn text" data-act="dlgClose">Cancel</button></div>`;
  if (d.kind === "nolora") inner = `<div class="hs">No internet route</div><div class="bm">The recipient is not reachable over the internet right now. Files over 8 KB are not sent over LoRa, so this one (${Math.ceil(d.data.length / 1024)} KB) waits until there is an internet route.${d.mime.startsWith("image/") ? "<br><br>Compress the picture to 8 KB and send it over LoRa now?" : "<br><br>Only pictures can be compressed."}</div><div class="acts"><button class="btn text" data-act="dlgClose">Cancel</button><button class="btn text" data-act="sendFull">Send full size</button>${d.mime.startsWith("image/") ? `<button class="btn text" data-act="toPic">Send over LoRa</button>` : ""}</div>`;
  return `<div class="scrim" data-act="scrim"><div class="dialog">${inner}</div></div>`;
}
function sheetHtml() {
  if (!UI.sheet) return "";
  return `<div class="scrim" data-act="sheetClose"></div><div class="sheet"><div class="handle"></div><div class="tl b">How this phone connects</div><div class="bm mute">You can change this any time. Your chats and your account stay.</div><div style="height:6px"></div>${modeChooser().replace('style="gap:8px;padding:0 16px"', 'style="gap:8px"')}<div class="bs mute" style="padding:8px 4px">In the simulator this phone is bound to node ${esc(NODE_LABEL || "?")}${MODE === "BLE" ? " (a handheld radio)" : MODE === "PHONE" ? " (the app on the internet)" : " (a host)"}. To change it, close the phone and add a new one.</div><button class="btn" data-act="sheetClose">Close</button></div>`;
}

// A sub-page (Shell.kt SubPage): back arrow and title, no tab bar.
const subScreen = (title, inner, actions = "") => `<div class="subhead"><button class="iconbtn on" data-act="back" title="Back">${icon("back")}</button><div class="${title.length > 22 ? "tm" : "tl"} b grow">${esc(title)}</div>${actions}</div><div class="main">${inner}</div>`;

// ---------- render ----------
let renderQueued = false;
function render() { if (!renderQueued) { renderQueued = true; requestAnimationFrame(doRender); } }
function doRender() {
  renderQueued = false;
  const root = $("#app");
  const ae = document.activeElement, focusId = ae && ae.id, sel = focusId && ae.selectionStart != null ? [ae.selectionStart, ae.selectionEnd] : null;
  root.querySelectorAll("[data-scroll]").forEach((e) => (UI.scroll[e.dataset.scroll + UI.tab] = e.scrollTop));
  const msgsEl = $("#msgs"), atBottom = msgsEl ? msgsEl.scrollHeight - msgsEl.scrollTop - msgsEl.clientHeight < 40 : true;
  const t = topScreen();
  if (t.s !== "chat") N.openConv = null;
  let screen;
  if (t.s === "home") screen = home();
  else if (t.s === "chat") screen = chatScreen(t.conv);
  else if (t.s === "contact") screen = `<div class="main">${contactScreen(t.addr)}</div>`;
  else if (t.s === "newchat") screen = subScreen("New chat", newChatScreen());
  else if (t.s === "me") screen = subScreen("Settings", meScreen(), settingsMenu());
  else screen = subScreen(t.s === "net" ? NET_TITLES[t.p] : ME_TITLES[t.p], `<div class="scroll" data-scroll="sub${t.p}">${t.s === "net" ? netPage(t.p) : mePage(t.p)}</div>`);
  const unread = Object.values(N.unread).reduce((a, b) => a + b, 0);
  const nav = t.s !== "home" ? "" : `<div class="navbar">${TABS.map(([k, l, ic]) => `<button class="navitem${UI.tab === k ? " sel" : ""}" data-act="tab" data-t="${k}"><span class="pill">${icon(ic)}${k === "CHATS" && unread ? `<span class="badge">${unread}</span>` : ""}</span><span class="lm">${l}</span></button>`).join("")}</div>`;
  const battery = N.stats[85];
  const status = `<div class="statusbar"><span>${new Date().toTimeString().slice(0, 5)}</span><span class="sp"></span>${MODE === "BLE" ? `<span class="lsm mute" style="margin-right:6px">LoRa</span>` : ""}${N.alive ? icon("wifi", 16) + icon("signal", 16) : `<span class="lsm" style="margin-right:4px">No service</span>`}${icon("battery", 16)}${battery != null ? `<span class="lsm">${battery}%</span>` : ""}</div>`;
  const toast = UI.toast ? `<div class="toast"><div class="grow"><div class="simtag">Simulator</div>${esc(UI.toast.text)}</div><button class="iconbtn" style="width:24px;height:24px;color:inherit" data-act="toastClose">${icon("close", 18)}</button></div>` : "";
  root.innerHTML = status + `<div class="main">${screen}</div>` + nav + dialogHtml() + sheetHtml() + callOverlay() + toast;
  root.querySelectorAll("[data-scroll]").forEach((e) => { const v = UI.scroll[e.dataset.scroll + UI.tab]; if (v) e.scrollTop = v; });
  drawMap();
  const m2 = $("#msgs");
  if (m2) { const n = m2.children.length; if (atBottom || UI.lastMsgCount !== n) m2.scrollTop = m2.scrollHeight; UI.lastMsgCount = n; }
  const slot = $("#mu-slot");
  if (slot && MU) {
    const cur = Pages.cur(), c = Pages.cache.get(Pages.key(cur.addr, cur.path));
    try { slot.append(MU.renderMarkup(c.markup, cur)); } catch (e) { slot.textContent = "The page could not be drawn: " + e.message; }
  } else if (slot) slot.textContent = "Loading the page renderer…";
  if (focusId) { const e = document.getElementById(focusId); if (e) { e.focus(); if (sel && e.setSelectionRange) try { e.setSelectionRange(sel[0], sel[1]); } catch (x) { /* not a text field */ } } }
  const comp = $("#composer"); if (comp) { comp.style.height = "24px"; comp.style.height = Math.min(120, comp.scrollHeight) + "px"; }
}

// ---------- input ----------
document.addEventListener("input", (e) => {
  const id = e.target.id, v = e.target.value;
  const t = topScreen();
  if (id === "composer") { UI.draft[t.conv] = v; UI.err = null; const was = !!$(".round[data-act=mic]"); if (was === !!v.trim() || v.length < 2) render(); else { const s = $(".round[data-act=send]"); if (s) s.disabled = !(v.trim() && bytes(v) <= maxText(t.conv)); } }
  else if (id === "filter") { UI.filter = v; render(); }
  else if (id === "annq") { UI.annQuery = v; render(); }
  else if (id === "pgurl") UI.pgInput = v;
  else if (id === "pgq") { UI.pgQ = v; render(); }
  else if (id === "myname") UI.myname = v;
  else if (id === "siteH" || id === "siteG" || id === "siteO") { UI.site = UI.site || {}; UI.site[id.slice(4).toLowerCase()] = v; }
  else if (id === "regions") UI.regions = v;
});
document.addEventListener("keydown", (e) => {
  if (e.key === "Enter" && e.target.id === "composer" && !e.shiftKey) { e.preventDefault(); act("send"); }
  if (e.key === "Enter" && e.target.id === "pgurl") act("pgGo");
});
let pressTimer = null;
document.addEventListener("pointerdown", (e) => {
  const b = e.target.closest("[data-act=bubble], [data-act=open]");
  if (!b) return;
  pressTimer = setTimeout(() => { pressTimer = "long"; UI.dialog = b.dataset.act === "bubble" ? { kind: "msg", id: +b.dataset.id } : { kind: "delchat", conv: b.dataset.c }; render(); }, 550);
});
document.addEventListener("pointerup", () => { if (pressTimer !== "long") clearTimeout(pressTimer); });
document.addEventListener("click", (e) => {
  if (pressTimer === "long") { pressTimer = null; return; }
  const el = e.target.closest("[data-act]");
  if (!el) return;
  if (el.dataset.act === "scrim" && e.target !== el) return;
  e.stopPropagation();
  act(el.dataset.act, el);
});

function act(a, el) {
  const d = el?.dataset || {};
  const t = topScreen();
  switch (a) {
    case "tab": select(d.t); return;
    case "back": back(); return;
    case "open": UI.err = null; if (t.s === "newchat") UI.stacks[UI.tab].pop(); else if (UI.tab !== "CHATS" && t.s === "contact") { UI.stacks.CHATS = []; UI.tab = "CHATS"; } go({ s: "chat", conv: d.c }); return;
    case "contact": go({ s: "contact", addr: d.a }); return;
    case "net": go({ s: "net", p: d.p }); if (d.p === "NEIGHBOURS") send(Cmd.getNeighbors()); return;
    case "page": go({ s: "page", p: d.p }); if (d.p === "ACCOUNT") send(Cmd.getPerson()); return;
    case "sheet": UI.sheet = true; break;
    case "sheetClose": UI.sheet = false; break;
    case "newchat": UI.ncErr = ""; go({ s: "newchat" }); return;
    case "me": go({ s: "me" }); return;
    case "chatF": UI.chatF = d.v; break;
    case "nodeF": UI.nodeF = d.v; break;
    case "mapF": UI.mapF = d.v; UI.mapSel = null; break;
    case "seg": UI.seg = +d.i; if (UI.seg === 1 && !Pages.cur()) Pages.home(); break;
    case "mapAprs": UI.mapAprs = !UI.mapAprs; UI.mapSel = null; break;
    case "mapSel": UI.mapSel = d.id || null; break;
    case "adv": UI.advanced = d.v === "1"; UI.menu = false; break;
    case "menu": UI.menu = !UI.menu; break;
    case "ntDm": UI.ntDm = UI.ntDm === false; break;
    case "ntCh": UI.ntCh = !UI.ntCh; break;
    case "trafficOn": UI.trafficOn = !UI.trafficOn; break;
    case "dlgOpen": UI.dialog = { kind: d.k }; break;
    case "qr": UI.ncErr = ""; simNote("Scanning a QR code needs the phone's camera, which the simulator does not have. Use a link or the address instead."); break;
    case "paste": navigator.clipboard?.readText().then((x) => { const e = $("#dlgAddr"); if (e && x) { e.value = x; } }).catch(() => {}); return;
    case "pageLink": showPages(); Pages.open(d.u); break;
    case "scrim": case "dlgClose": UI.dialog = null; break;
    case "chOk": { const ch = $("#dlgCh").value; if (ch.trim()) { joinChannel(ch); UI.dialog = null; if (t.s === "newchat") UI.stacks[UI.tab].pop(); } break; }
    case "addrOk": {
      const raw = $("#dlgAddr").value.toLowerCase(), addr = (raw.match(/[0-9a-f]{32}/) || [""])[0];
      if (addr) { UI.dialog = null; if (t.s === "newchat") UI.stacks[UI.tab].pop(); go({ s: "chat", conv: "dm:" + addr }); return; }
      break;
    }
    case "nick": UI.dialog = { kind: "nick", addr: d.a }; break;
    case "nickOk": { const v = $("#dlgNick").value.trim(); if (v) N.nick[UI.dialog.addr] = v; else delete N.nick[UI.dialog.addr]; UI.dialog = null; break; }
    case "copyMsg": navigator.clipboard?.writeText(N.msgs.find((x) => x.id === UI.dialog.id)?.text || ""); UI.dialog = null; break;
    case "delMsg": { const m = N.msgs.find((x) => x.id === UI.dialog.id); if (m) deleteMessage(m); UI.dialog = null; break; }
    case "cancelMsg": { const m = N.msgs.find((x) => x.id === UI.dialog.id); if (m) cancelMsg(m); UI.dialog = null; break; }
    case "delChatOk": {
      const c = UI.dialog.conv;
      N.msgs = N.msgs.filter((x) => x.conv !== c); delete N.unread[c];
      if (N.hostHistory) send(Cmd.histDelete(c.split(/:(.*)/s)[1], 2, 0, new Uint8Array(0)));
      UI.dialog = null; break;
    }
    case "bubble": UI.shown = UI.shown === +d.id ? null : +d.id; break;
    case "send": { const txt = UI.draft[t.conv] || ""; if (!N.me || !txt.trim()) return; UI.err = sendText(t.conv, txt); if (!UI.err) UI.draft[t.conv] = ""; break; }
    case "call": Calls.start(d.a); return;
    case "hangup": Calls.hangup(); return;
    case "answer": Calls.answer(); return;
    case "mute": Calls.s.muted = !Calls.s.muted; break;
    case "speaker": Calls.s.speaker = !Calls.s.speaker; break;
    case "trace": trace(d.a); simNoteIfLater(); break;
    case "fav": { const i = N.favUsers.indexOf(d.a); if (i >= 0) N.favUsers.splice(i, 1); else N.favUsers.push(d.a); break; }
    case "announce": send(Cmd.announce()); break;
    case "sync": personSetup(PersonOp.SYNC); break;
    case "person": personSetup(+d.op); break;
    case "restore": personSetup(PersonOp.RESTORE, ($("#pwords")?.value || "").trim().toLowerCase().split(/\s+/).join(" ")); break;
    case "phraseDone": N.phrase = null; break;
    case "addDev": UI.adding = true; break;
    case "addCancel": UI.adding = false; break;
    case "linkDev": { const a = ($("#linkaddr")?.value || "").trim().toLowerCase(); if (/^[0-9a-f]{32}$/.test(a)) { N.lastError = null; send(Cmd.linkDevice(req(), a)); } else N.lastError = "Enter the 32-character address the new device shows."; break; }
    case "removeDev": personSetup(PersonOp.REMOVE, d.a); break;
    case "verify": { const k = N.keys[d.a]; if (N.verified[d.a] === (k && hexOf(k))) delete N.verified[d.a]; else if (k) N.verified[d.a] = hexOf(k); break; }
    case "saveSite": {
      const h = parseFloat(($("#siteH")?.value || "").replace(",", ".")) || 0, g = parseFloat(($("#siteG")?.value || "").replace(",", ".")) || 0;
      send(Cmd.setSite(Math.max(0, Math.min(65535, Math.round(h * 10))), Math.max(-128, Math.min(127, Math.round(g * 2))), ($("#siteO")?.value || "").trim()));
      send(Cmd.getSite()); send(Cmd.announce()); UI.site = undefined; break;
    }
    case "clearSite": { send(Cmd.setSite(0, 0, "")); send(Cmd.getSite()); UI.site = undefined; break; }
    case "saveName": { const v = ($("#myname")?.value || "").trim(); send(Cmd.setName(v)); send(Cmd.getName()); send(Cmd.announce()); UI.myname = undefined; break; }
    case "saveRegions": send(Cmd.setRegions(N.regions?.strict || false, ($("#regions")?.value || "").trim())); send(Cmd.getRegions()); break;
    case "prec": { const sh = N.sharing; send(Cmd.setSharing(+d.i, Math.round(sh.lat * 1e7), Math.round(sh.lon * 1e7), sh.telemetry)); send(Cmd.getSharing()); break; }
    case "tel": { const sh = N.sharing; send(Cmd.setSharing(sh.prec, Math.round(sh.lat * 1e7), Math.round(sh.lon * 1e7), !sh.telemetry)); send(Cmd.getSharing()); break; }
    case "role": send(Cmd.setRole(+d.i)); send(Cmd.getStats()); break;
    case "hideAlert": N.dismissed.add(d.k); break;
    case "toastClose": UI.toast = null; break;
    case "attach": pickFile(t.conv); return;
    case "mic": startRec(); return;
    case "recCancel": stopRec(false); return;
    case "recSend": stopRec(true); return;
    case "play": playVoice(+d.id); return;
    case "picPick": { const o = UI.dialog.opts[+d.i], conv = UI.dialog.conv; UI.dialog = null; UI.err = sendFile(conv, o.data, o.mime, o.name, LORA_FILE); break; }
    case "sendFull": { const x = UI.dialog; UI.dialog = null; UI.err = sendFile(x.conv, x.data, x.mime, x.name); break; }
    case "toPic": { const x = UI.dialog; askPicture(x.conv, x.data, x.mime, x.name); return; }
    // Pages
    case "pgBack": if (Pages.history.length) Pages.back(); else select("CHATS"); return;
    case "pgFwd": Pages.fwd(); return;
    case "pgReload": Pages.reload(); return;
    case "pgHome": UI.editingUrl = false; Pages.home(); return;
    case "pgEdit": if (!UI.editingUrl && Pages.cur()) { UI.editingUrl = true; UI.pgInput = Pages.url; render(); setTimeout(() => { const i = $("#pgurl"); if (i) { i.focus(); i.select(); } }, 30); } return;
    case "pgCancel": UI.editingUrl = false; break;
    case "pgGo": { const v = ($("#pgurl")?.value || "").trim(); if (v) { UI.editingUrl = false; UI.pgInput = undefined; Pages.open(v); } return; }
    case "pgOpen": Pages.open(d.u); return;
    case "pgFav": { const a2 = Pages.cur().addr, i = Pages.favPages.indexOf(a2); if (i >= 0) Pages.favPages.splice(i, 1); else Pages.favPages.push(a2); break; }
    case "noop": return;
  }
  render();
}
function simNoteIfLater() { /* the engine's own Error reply (if any) becomes the note */ }

// ---------- files, pictures and voice from the composer ----------
function pickFile(conv) {
  const inp = document.createElement("input");
  inp.type = "file";
  inp.onchange = async () => {
    const f = inp.files[0]; if (!f) return;
    const data = new Uint8Array(await f.arrayBuffer()), mime = f.type || "application/octet-stream", name = f.name || "file";
    queryFileLimit(conv.slice(3), (l) => {
      note(l == null ? "File route: no answer from the node" : `File route: up to ${Math.floor(l.max / 1024)} KB, via LoRa ${l.viaLora}, post office ${l.mailbox}`);
      const lora = l ? l.viaLora && !l.mailbox : fileMax() <= LORA_FILE;
      if (l && l.mailbox && data.length > LORA_FILE) { UI.dialog = { kind: "nolora", conv, data, mime, name }; render(); }
      else if (mime.startsWith("image/") && lora) askPicture(conv, data, mime, name);
      else { UI.err = sendFile(conv, data, mime, name); render(); }
    });
  };
  inp.click();
}
async function canvasOf(data, mime, maxSide) {
  const bmp = await createImageBitmap(new Blob([data], { type: mime }));
  const k = Math.min(1, maxSide / Math.max(bmp.width, bmp.height));
  const c = document.createElement("canvas");
  c.width = Math.max(1, Math.round(bmp.width * k)); c.height = Math.max(1, Math.round(bmp.height * k));
  c.getContext("2d").drawImage(bmp, 0, 0, c.width, c.height);
  return c;
}
const blobBytes = async (c, type, q) => new Uint8Array(await (await new Promise((r) => c.toBlob(r, type, q))).arrayBuffer());
// Colour, grey or dots (Images.kt shrink / grey / dots), each at most 8 KB.
async function askPicture(conv, data, mime, name) {
  UI.dialog = { kind: "pic", conv, opts: null }; render();
  const base = name.replace(/\.[^.]*$/, "");
  const opts = [];
  try {
    let colour = data, cm = mime;
    for (let side = 640; colour.length > LORA_FILE && side >= 64; side = Math.round(side * 0.75)) { colour = await blobBytes(await canvasOf(data, mime, side), "image/webp", 0.5); cm = "image/webp"; }
    opts.push({ title: "Colour", sub: "Best picture", data: colour, mime: cm, name: cm === mime ? name : base + ".webp" });
    const g = await canvasOf(data, mime, 320), gx = g.getContext("2d"), px = gx.getImageData(0, 0, g.width, g.height);
    for (let i = 0; i < px.data.length; i += 4) { const y = 0.299 * px.data[i] + 0.587 * px.data[i + 1] + 0.114 * px.data[i + 2]; px.data[i] = px.data[i + 1] = px.data[i + 2] = y; }
    gx.putImageData(px, 0, 0);
    let grey = await blobBytes(g, "image/webp", 0.4);
    for (let q = 0.3; grey.length > LORA_FILE && q > 0.05; q -= 0.1) grey = await blobBytes(g, "image/webp", q);
    opts.push({ title: "Grey, small", sub: "Fastest; text stays readable", data: grey, mime: "image/webp", name: base + ".webp" });
    const dc = await canvasOf(data, mime, 200), dx = dc.getContext("2d"), dp = dx.getImageData(0, 0, dc.width, dc.height);
    for (let i = 0; i < dp.data.length; i += 4) { const y = 0.299 * dp.data[i] + 0.587 * dp.data[i + 1] + 0.114 * dp.data[i + 2]; const v = y > 128 ? 255 : 0; dp.data[i] = dp.data[i + 1] = dp.data[i + 2] = v; }
    dx.putImageData(dp, 0, 0);
    opts.push({ title: "Dots", sub: "Retro look, best for drawings", data: await blobBytes(dc, "image/png"), mime: "image/png", name: base + ".png" });
  } catch (e) { note("Picture: " + e.message); }
  for (const o of opts) o.url = URL.createObjectURL(new Blob([o.data], { type: o.mime }));
  if (UI.dialog?.kind === "pic") { UI.dialog.opts = opts.filter((o) => o.data.length <= LORA_FILE); render(); }
}
async function startRec() {
  const conv = topScreen().conv;
  try {
    const stream = await navigator.mediaDevices.getUserMedia({ audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true } });
    const ctx = new AudioContext(), src = ctx.createMediaStreamSource(stream), node = ctx.createScriptProcessor(4096, 1, 1), chunks = [];
    node.onaudioprocess = (e) => chunks.push(new Float32Array(e.inputBuffer.getChannelData(0)));
    src.connect(node); node.connect(ctx.destination);
    UI.rec = { stream, ctx, node, chunks, started: Date.now(), conv };
    UI.recTimer = setInterval(() => { if ((Date.now() - UI.rec.started) / 1000 >= 20) stopRec(true); else render(); }, 250);
  } catch (e) { UI.err = "The microphone could not be opened"; }
  render();
}
async function stopRec(sendIt) {
  const r = UI.rec; if (!r) return;
  UI.rec = null; clearInterval(UI.recTimer);
  r.node.disconnect(); r.stream.getTracks().forEach((t) => t.stop());
  const rate = r.ctx.sampleRate; await r.ctx.close();
  render();
  if (!sendIt) return;
  const len = r.chunks.reduce((n, c) => n + c.length, 0);
  if (len < rate * 0.3) { UI.err = "Too short"; render(); return; }
  const all = new Float32Array(len); let o = 0; for (const c of r.chunks) { all.set(c, o); o += c.length; }
  const off = new OfflineAudioContext(1, Math.ceil(len * 8000 / rate), 8000);
  const buf = off.createBuffer(1, len, rate); buf.copyToChannel(all, 0);
  const s = off.createBufferSource(); s.buffer = buf; s.connect(off.destination); s.start();
  const out = (await off.startRendering()).getChannelData(0);
  let peak = 0; for (const v of out) peak = Math.max(peak, Math.abs(v));
  const gain = peak > 0 ? Math.min(0.9 / peak, 8) : 1;
  const pcm = new Int16Array(out.length);
  for (let i = 0; i < out.length; i++) pcm[i] = Math.max(-32768, Math.min(32767, Math.round(out[i] * gain * 32767)));
  try { const data = await Reuse.voiceEncode(pcm); UI.err = sendFile(r.conv, data, VOICE_MIME, "voice.c2"); }
  catch (e) { UI.err = "Could not encode the voice message: " + e.message; }
  render();
}
let player = null;
async function playVoice(id) {
  if (player) { player.pause(); player = null; if (UI.playing === id) { UI.playing = null; render(); return; } }
  const m = N.msgs.find((x) => x.id === id); if (!m?.data) return;
  try {
    player = new Audio(URL.createObjectURL(Reuse.wavBlob(await Reuse.voiceDecode(m.data))));
    UI.playing = id; player.onended = () => { UI.playing = null; player = null; render(); };
    player.play();
  } catch (e) { note("Voice: " + e.message); }
  render();
}

// ---------- the link to the simulator ----------
const decoder = new FrameDecoder();
window.addEventListener("message", (e) => {
  const d = e.data;
  if (!d || e.source !== parent) return;
  if (d.simAlive !== undefined && d.simAlive !== N.alive) {
    N.alive = d.simAlive;
    N.offlineWhy = N.alive ? "" : "The simulated node is down (power cut, destroyed or switched off).";
    if (N.alive) flushQueued();
  }
  if (d.simFrames) for (const f of d.simFrames) for (const fr of decoder.push(Uint8Array.from(f))) { try { onEvent(decodeEvent(fr)); } catch (err) { note("Event skipped: " + err.message); } }
  // The engine was rebuilt (a phone was added, the scenario changed): the
  // node's phone state is new, so connect again; chats stay on this phone.
  if (d.simAprs) { N.aprs = d.simAprs.data; render(); }
  if (d.simReset) { onOpen(); askAprs(); }
  if (d.simFrames || d.simAlive !== undefined || d.simReset) render();
});

// Dark or light, following the simulator page (same origin).
function theme() {
  let dark = false;
  try { const t = parent.document.documentElement.dataset.theme; dark = t === "dark" || (t !== "light" && matchMedia("(prefers-color-scheme: dark)").matches); }
  catch (e) { dark = matchMedia("(prefers-color-scheme: dark)").matches; }
  if (Q.get("theme")) dark = Q.get("theme") === "dark";
  if (dark !== UI.dark) { UI.dark = dark; document.documentElement.classList.toggle("dark", dark); render(); }
}
setInterval(theme, 500);
theme();

// Status every 15 s (5 s with neighbours while the Network tab is open), as Node.kt's poll.
let lastPoll = 0;
setInterval(() => {
  const fast = UI.tab === "NETWORK";
  if (Date.now() - lastPoll < (fast ? 5000 : 15000)) return;
  lastPoll = Date.now();
  send(Cmd.getStats());
  if (fast) send(Cmd.getNeighbors());
  // As Network.kt: a host on the phone lists its backbones.
  if (fast && Calls.possible()) send(Cmd.getBackbones());
}, 1000);
setInterval(() => { if (Calls.s.phase === "ACTIVE" || UI.tab === "CONTACTS" || topScreen().p === "ANNOUNCES") render(); }, 1000);

onOpen();
render();
// For tests driving the page (headless browser): the state and the actions.
window.MaarseApp = { N, UI, act, Pages, Calls };

// The host's APRS gateway (when this node runs one) tells which stations it has heard; the
// simulator answers what GET /api/aprs/stations would, from the engine's station table.
function askAprs() { parent.postMessage({ simPhone: PHONE, aprs: 1 }, "*"); }
askAprs();
setInterval(askAprs, 5000);
