# 0017: Each phone and browser gets its own key from the host

- **Status:** accepted; built in the working copy (host, PC web client, Android app), not released
- **Date:** 2026-12-04

## Context

A host (the PC, a Pi, a server) let every phone and browser in with one shared access key in `access-key.txt`.
That key had to be typed (address and key) on each device, and one device could not be shut out without changing
the key and so shutting out all of them.

## Options

1. Keep the shared key. Simple, but "remove this phone" is impossible and typing a key is not for ordinary people.
2. Let the host accept the device certificates of the linked-devices feature (signed by the account's master
   identity).
3. Give every device its own key when it is approved with a one-time code, and keep only a hash of it on the host.

## Decision

Option 3, with the shared key kept as an emergency access (a server has no account; pairing might fail).

Why not option 2 now: a phone that follows a computer is a viewer of that computer's node, not a second chat
identity, and a browser would need its own signing key in the page (support and storage differ). Option 3 gives the
same result for the person (nothing to type, one device removable on its own) with what the host already has. A
signature-based proof can replace the key later without changing the screens.

How it works (`maarse-host/src/clients.rs`):

- A signed-in device asks for a pairing code: six digits, two minutes, one use, five wrong tries.
- The new device sends the code and a name to `/api/clients/enroll` and receives a key `<id>.<secret>` once.
- The host stores a SHA-256 hash of the secret, never the secret. At most 8 devices.
- Removing a device deletes its entry; its key stops working at once; the others are untouched.
- The phone finds the computer without an address: the host announces `_maarse._tcp` with mDNS (name and port
  only). Finding is not access; the code is.

## Consequences

- Same network or a VPN only. No relay through a public server.
- mDNS needs multicast. Where it is blocked (guest Wi-Fi, some VPNs) the phone cannot find the computer and the
  person types the address instead; the QR code carries the address too.
- A pairing code seen by someone nearby can be used by them within two minutes. The screen says so and shows which
  device asks.
- The key is sent in the clear over HTTP on the local network, exactly like the shared key was. Put HTTPS in front
  for anything beyond a home network.
- `--no-lan-announce` turns the announcement off.

## Evidence

`cargo test -p maarse-host clients::` (pairing, five wrong tries, one use, hash only on disk, restart, removal, the
device limit). A real host with `--require-key` was driven with curl: no key 403, shared key 200, device key 200 over
HTTP and WebSocket, wrong secret 403, reused code 403, removed device 403 while the other device and the shared key
stayed 200. `cargo test -p maarse-host --lib lan_announce -- --ignored` finds the announcement again on a network
with multicast.
