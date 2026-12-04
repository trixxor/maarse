# 0018: Hosts share anonymous radio statistics by default, with a daily address hash

- **Status:** accepted; built in the working copy (host, settings in PC web client and Android app), not released.
  nj01 runs it since 2026-12-05 with `--observe-open` (built from the uncommitted working copy)
- **Date:** 2026-12-04

## Context

MeshCore has observers: hosts that report what their radio hears to a shared server. Må:rse had the reporting
(`--observe-to`, `docs/denmark/README.md`) but only for reporters listed by the collector. For a coverage picture of
Denmark the ordinary host must report without anyone configuring a collector, with an opt-out.

A report carries the reporter's address (it is a signed direct message), and the public feed showed it as it is. For a
phone that moves, that is a trail of where a person has been.

## Options

1. Keep the allowed list: nobody reports without the collector adding them by hand.
2. Report by default and show the address as it is.
3. Report by default; show a moving device's address as a hash that changes every day; keep the real address of
   fixed repeaters (the Real network map places a ring at the reporter).

## Decision

Option 3.

- A host reports to nj01 unless `--no-observe` (the person's opt-out, in Settings and in the setup guide). Explicit
  `--observe-to` wins. A collector (maarse-server) never reports to itself.
- The default reports only what the radio heard: no own sends, no backbone traffic. Never text, contacts or position.
- A collector started with `--observe-open` also accepts reports from nodes it has seen announced. They are marked
  `verified: false`, limited per reporter, and shown with the address hash (`SHA-256("maarse/observer-day/v1" | UTC day |
  address)`, 16 bytes) unless the report says it comes from a fixed node (report flag bit 0, set by hosts running as
  repeater or anchor). A reporter on the allowed list is verified and shown as it is.
- The wire context is `OBS2` (one flags byte added). Newest versions only.

## Consequences

- Statistics from unknown reporters are their own word: a false one can be sent. They are marked and limited, and the
  coverage views should show unverified data differently from verified data (not done yet).
- A fixed node claims to be fixed; a portable device that claims it only publishes its own address.
- The day hash cannot be followed from one day to the next, but within a day a device is one observer. Whoever also
  runs the collector still sees the address in the sealed message; this is protection against the public feed, not
  against nj01.
- nj01 has `--observe-open` in its settings since 2026-12-05. No report from an ordinary host has been seen there yet.
- Standing off: `--no-observe` sends nothing.

## Evidence

`cargo test -p maarse-host --lib observe` (unknown reporter refused, known reporter accepted and marked unverified,
portable address hidden, the hash differs from day to day and is stable within a day, fixed nodes and listed reporters
keep their address, only radio reception reported, the fixed flag travels). `python tools/observer_test.py` passes
(test hosts run with `--no-observe` so they never report to the real collector).
