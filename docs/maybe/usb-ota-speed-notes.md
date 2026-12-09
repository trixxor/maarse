# USB firmware push speed (2026-12-09)

## Result
- Cause: not the firmware. Two client-side effects:
  1. `radios.py` `Radio.ask` pumps in 0.2 s slices and only returns when the slice ends, so every 200-byte chunk cost ~250 ms (0.78 KB/s measured, 50 blocks in 12.5 s).
  2. Stop-and-wait with one chunk in flight. Even with a fast client the round trip is ~15.5 ms (median; 94 ms max when a 4 KB sector is erased), which is ~11-13 KB/s. The host's USB reader also has a 10 ms read timeout before it writes queued commands.
- Firmware flash erase/write, per-block meta writes and USB read path are fine: 16 chunks in flight gave 48 KB/s with no loss.

## Measurements (Heltec V4, COM6, 0.9.18, release image 1.32 MB as payload)
| Client | Chunk | In flight | KB/s |
|---|---|---|---|
| radios.py ask (original tool) | 200 | 1 | 0.78 |
| fast reader | 200 | 1 | 11.5 |
| fast reader | 240 | 1 | 13.4 |
| fast reader | 240 | 4 | 40.2 |
| fast reader | 240 | 8 | 42.7 (37.7 over 580 KB) |
| fast reader | 240 | 16 | 48.1 |
Chunk 252 is refused (MAX_TEXT is 240). Full image arrived and state was VERIFIED (hash ok); board then reset to IDLE.

Rerun: copy a signed `<name>.manifest` + `<name>.bin` (e.g. from the GitHub release, flag allow-downgrade is set) and run
`python docs/maybe/fw-trial-tools/otapush_fast.py COM6 <name> 8`.

## Changes
- `maarse-host/src/fwupdate.rs`: CHUNK 200 -> 240, WINDOW 8 chunks in flight, progress taken from the highest `next`, stall (no progress for REPLY_WAIT) -> OtaStatus -> resend from the node's offset; OtaEnd sent once; REPLY_WAIT 400 ms in tests. NodeSim got `lose_every`; new test `lost_chunks_are_resent_from_where_the_node_is`.
- No firmware or protocol change (the node already answers a wrong offset with where it is).
- `docs/maybe/fw-trial-tools/otapush_fast.py`: windowed push tool.

## Tests
`cargo test -p maarse-host fwupdate` (9 pass), `cargo test -p maarse-host --lib links` (12 pass).

## Left / untested
- The Rust host itself was not run against the board (Python reproduces its strategy). Expected ~40 KB/s over USB.
- Wi-Fi and Bluetooth links not measured with a window; loss recovery only tested in the simulator.
- GFSK link will need its own measurement; this shows the node's write path can take at least 48 KB/s.
