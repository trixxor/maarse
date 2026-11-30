// War driving: the dashboard's page for the contributors, and its settings fields.
// maarse-server puts this script at the end of the dashboard page (server.html), so it adds to what that page
// defines: PAGES, FIELDS, show, render and table.
(() => {
  "use strict";
  PAGES.wardriving = "War driving";
  const tab = document.createElement("button");
  tab.dataset.p = "wardriving";
  tab.textContent = PAGES.wardriving;
  $("nav").insertBefore(tab, $("nav").querySelector('[data-p="conns"]'));
  const view = document.createElement("div");
  view.className = "page";
  view.dataset.page = "wardriving";
  view.innerHTML = `<section>
    <h2>Contributors</h2>
    <p class="help">Everyone who shares war driving measurements with this server. Deleting removes a contributor and all its points. A blocked contributor can send nothing new, but can still delete its own data.</p>
    <div class="row"><button class="b" id="wd-reload">Reload</button></div>
    <div class="tablewrap" id="wd-table"></div>
    <div class="msg" id="wd-msg"></div>
  </section>`;
  document.querySelector("main").appendChild(view);

  FIELDS.splice(FIELDS.findIndex(x => x.f === "--public-history-hours") + 1, 0,
    { f: "--wardriving-uploads", label: "Accept war driving uploads", help: "Receive war driving measurements and publish them to everyone as open data (CC0). When off, contributors can still delete their data", kind: "flag" },
    { f: "--wardriving-limit-mb", label: "War driving storage limit (MB)", help: "most room for war driving data (default 500); when it is full, uploads are refused and nothing is thrown away", kind: "number" },
    { f: "--wardriving-delay-min", label: "War driving publication delay (minutes)", help: "How long after an upload others see a point (default 60). The one who sent it sees it at once. 0 publishes at once", kind: "number" },
    { f: "--wardriving-proxy", label: "War driving trusted proxy", help: "IP address of the reverse proxy in front of this server. Only from this address is the forwarded client address believed, for the war driving limits. Without it, everyone behind a proxy shares one limit", kind: "text" });

  let contributors = null;
  const say = (text, good) => { const m = $("wd-msg"); m.className = "msg" + (text ? good ? " good" : " bad" : ""); m.textContent = text; };

  function draw() {
    if (!contributors) return;
    const button = (c, action, text, danger) => `<button class="b${danger ? " danger" : ""}" data-wd="${action}" data-id="${esc(c.id)}">${text}</button>`;
    table("wd-table", ["Nickname", "ID", "Points", "Blocked", ""], contributors.map(c => [
      { h: c.nickname ? `<span translate="no">${esc(c.nickname)}</span>` : "anonymous", s: (c.nickname || "").toLowerCase() },
      { h: `<span class="mono">${esc(short(c.id))}</span>`, s: c.id },
      c.points,
      { h: c.blocked ? "Blocked" : "", s: c.blocked ? 1 : 0 },
      { h: `${button(c, "rename", "Rename")} ${button(c, c.blocked ? "unblock" : "block", c.blocked ? "Unblock" : "Block")} ${button(c, "delete", "Delete", true)}` },
    ]), { num: [2], empty: "No contributors yet." });
  }

  async function load() {
    try {
      const r = await fetch("/api/wardriving/contributors", { cache: "no-store", credentials: "same-origin" });
      if (r.status === 401) { location.href = "/login"; return; }
      const reply = await r.json();
      if (!r.ok) { say(reply.error, false); return; }
      contributors = reply.contributors;
      draw();
    } catch { say("Could not reach the server.", false); }
  }

  async function act(request) {
    say("", true);
    try {
      const r = await fetch("/api/wardriving/contributor", { method: "POST", credentials: "same-origin", headers: { "Content-Type": "application/json" }, body: JSON.stringify(request) });
      if (r.status === 401) { location.href = "/login"; return; }
      if (!r.ok) say((await r.json()).error, false);
      await load();
    } catch { say("Could not reach the server.", false); }
  }

  $("wd-reload").onclick = () => { say("", true); load(); };
  $("wd-table").addEventListener("click", e => {
    const b = e.target.closest("button[data-wd]");
    const c = b && contributors.find(x => x.id === b.dataset.id);
    if (!c) return;
    const action = b.dataset.wd;
    if (action === "rename") {
      const name = prompt("New nickname (leave empty to remove it):", c.nickname || "");
      if (name !== null) act({ id: c.id, action, nickname: name === "" ? null : name });
    } else if (action !== "delete" || confirm(`Delete ${c.nickname || short(c.id)} and all its points? This cannot be undone.`)) {
      act({ id: c.id, action });
    }
  });

  const showOthers = show;
  show = p => { showOthers(p); if (page === "wardriving") load(); };
  const renderOthers = render;
  render = () => { renderOthers(); if (page === "wardriving") draw(); };
})();
