# Batch D notes (PC web client, channel areas)

Done (all in maarse-client/index.html, sw.js cache bumped to maarse-v15):
- Area chip (header, Maarse channels and MeshCore Public/channels) + sheet "Who gets your messages?".
- Area label on received messages, filter chips (per chat in localStorage `maarse:area-filter`), chat list " · area".
- MeshCore Sending settings label; join box hint now "#channel".
- tools/region_id_test.mjs extracts regionId from index.html (markers region-id:begin/end) and checks the vectors.
- i18n/pending-web.json holds the new Danish strings (da.json untouched). The sheet's Save button reuses the existing "Save" key.

Left / not verified:
- Phone width and MeshCore chip/filter not seen in a browser (window resize did not change the viewport; MeshCore needs a backbone, read-only rule).
- Region labels were checked with injected messages; the host in this branch does not fill `region` yet (batch A).
- Setting an area from a joined channel was checked end to end against a test host (name@area comes back in ChannelJoined and survives reload).

Rerun: `cargo build -p maarse-host`, run `target/debug/maarse-host.exe --data <tmp> --http 127.0.0.1:8091 --listen off`, `node tools/region_id_test.mjs`.
