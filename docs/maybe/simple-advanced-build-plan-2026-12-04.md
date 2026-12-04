# Simple / Advanced settings: build plan (2026-12-04)

Mockup: `docs/mockups/setup-modes.html` (phone + PC, English and Danish). Inventory:
`settings-inventory-2026-12-04.md`. Status: **proposal, being built**. Nothing here is released.

## Decisions (user, 2026-12-04)

1. **Observer** ("share anonymous statistics"): per device, default on, opt-out in the guide. The sender address is
   **re-hashed**, not raw (a fresh hash, so a sender cannot be followed from day to day).
2. **Settings for an unreachable repeater are refused**, not queued. The person is told the repeater did not answer.
3. **A settings register** is the single source for what each setting is, where it lives and which mode shows it.
4. **More languages must be easy to add later.** One file per language, English is the fallback, no language is
   special in code.
5. **Repeater batches:** up to **10** repeaters, changed **one at a time** (sequential), each with its own status.
6. **Access to a host** uses the device certificate (signed by the account's master identity) instead of one shared
   key. The shared key stays as an emergency access for hosts without an account (a server) and in Advanced.
7. Only the same network or a VPN for phone and computer links. No relay through nj01 for this.
8. A radio has no "Remove" in My devices; it follows the device it is paired with.

## Facts checked in code

- Host access today: one shared key in `<data>/access-key.txt` (`maarse-host/src/web.rs` `access_token`, `allowed`,
  `accept`). Android sends `prefs.remoteKey` (`Node.kt`). From the computer itself no key is needed unless
  `--require-key`.
- Linked devices: device certificates signed by the master identity M (`maarse-crypto/src/person.rs`, max 4 devices),
  QR or six-word linking. The host does not use them for access yet.
- No mDNS anywhere in the project.
- Remote admin in the firmware (`on_control`): radio values with trial and confirm, role, name, regions, sharing,
  site, BLE name and code, OTA. Not remote: Wi-Fi, the administrator list, announce.

## Tasks

### A. Foundation
1. Settings register, one source, machine readable; generate `docs/reference/settings.md` from it.
2. Language files: one JSON per language with English fallback; a check that every key exists in English.

### B. Access and linked devices (host + core)
3. Host checks device certificates (challenge and answer, M signature, revoked list). Emergency key stays.
4. Host knows M and receives revocations.
5. Browser proof of its device key (stored in the browser, what happens when browser data is cleared).
6. Pairing: one-time code (2 minutes) and QR; six-digit code as alternative.
7. mDNS: host announces `_maarse._tcp`; Android finds it (NsdManager); Windows/Linux without Bonjour.
8. Remove a device: certificate revoked, host refuses it, the device sees a clear message.
9. Tests: extend `tools/linked_devices_test.py` (certificate access, revocation, wrong or expired code).

### C. Observer
10. Per-device setting (settings.txt, default on) and a step in the setup guide. `--observe-to` exists.
11. Daily re-hashed sender address.
12. nj01 receives and shows it (deploy only when asked).
13. Document exactly what is sent and never sent.

### D. Remote repeaters
14. Refuse with a clear message when the repeater does not answer.
15. Select up to 10, change one setting, send one repeater at a time, status per repeater.
16. Lists and filters: favourites, needs attention (battery, not heard, waiting), search by name and tag.
17. Show trial-and-confirm for radio changes ("Try on the repeater").
18. Firmware: probably unchanged. If anything needs it, check stack (ESP < 100 B spare) and flash (XIAO 4 KB) first.

### E. App: Simple and Advanced
19. First start per the mockup; radio asked once; remove "Yes -> Mode.BLE" contradiction.
20. Simple Me page: status card, three rows, My devices, notifications.
21. Advanced: My radio (with firmware), Internet and sharing, Messages and sound, MeshCore (violet), Tools, This phone.
22. One way to change a value: tap the row, change in a sheet (phone) or dialog (PC). Power warning above the preset.
23. Menu at the top: Simple / Advanced. No "host or radio is host" switch.
24. Chats, Map, Nodes (sensors, pages) and Mesh as in the mockup, where they differ from today.

### F. Web client (same work, same words)
25. Everything in D and E; PC rows like phone rows, no "Change" buttons.

### G. Documentation and checks
26. AGENTS.md sync rule: threat model (certificate access), protocol spec, set-up guide, new how-tos (my devices,
    observer), an ADR for certificate access, generated settings reference.
27. Tests: Rust unit tests, `tools/phone_parity_test.mjs`, headless setup test, Android unit tests, real devices.
28. Danish (and the structure for more languages).

## Status (end of the first building round, 2026-12-04)

Built in the working copy, not committed, not released:

- **B3, B6, B7, B8, B9 (host):** `maarse-host/src/clients.rs`: a key per device, pairing code, hash only on disk,
  removal. `web.rs` accepts it for HTTP and WebSocket next to the shared key (kept as emergency access).
  `lan_announce.rs`: mDNS `_maarse._tcp`, `--no-lan-announce`. Unit tests; a real host driven with curl; the mDNS
  announcement found again on this machine. **Decision change:** the key is per device and issued by the host, not a
  certificate signed by the master identity (see ADR 0017 for why).
- **Android:** `Pairing.kt` (finds the computer, sends the code, keeps the key), "Link to this computer" instead of
  typing address and key (QR scan too), "Phones and computers that follow this host" (list, add, remove) in Account
  and devices, Simple/Advanced with the menu at the top of Settings, the Simple page, Internet and sharing / Tools
  renames. Compiles; not run on a phone.
- **PC web client:** the same list, add (code + QR) and remove in Account and devices; "Link to this computer" with a
  code in the remote view; Simple/Advanced menu in Settings (Simple shows 7 items, Advanced all). Browser-checked
  against a real host; not run from a second machine.
- Docs: ADR 0017, how-to `guides/link-a-phone-to-a-computer.md`, threat model row, regenerated settings reference,
  Danish texts in `i18n/da.json`. More languages: add `i18n/<code>.json`; the host, the web client and the app list
  every file in that folder and fall back to English.

**Not built yet** (and why):

- **Observer (C):** needs a decision first. A default-on opt-out means nj01 must accept observations from reporters it
  does not know; today it accepts only identities listed under `--observe-allow`, and a report carries the reporter's
  address (the public feed shows it raw, and the Real network map uses it to place rings). Re-hashing it daily breaks
  that placement for fixed repeaters. Needs: what nj01 accepts from unknown reporters (rate limit, marked
  unverified), and which observers keep a stable address (fixed repeaters).
- **Remote repeaters (D):** refuse when no answer, up to 10 selected and changed one at a time, lists with filters.
- **Setup guide steps (E):** the first-start steps of the mockup (what you can and cannot do, Help the network).
- **Advanced regrouping (E):** "My radio" as one page (role, frequency, place, Bluetooth, firmware) and the one way of
  changing a value (sheet or dialog) are not done; Advanced is the existing page with two renames.
- **Settings register (A1):** the single machine-readable list. Not started.
- Phone parity tests (`tools/phone_parity_test.mjs`) and the headless setup test were not run after these changes.

## Order

A, then B (first start and My devices depend on it), then C and D (host) in parallel with E and F (screens).

## Status (2026-12-05)

Built since the first round (committed locally, not pushed): observer (default on, open collecting, unverified marking, daily address
hash, `--no-observe`; ADR 0018; nj01 runs it with `--observe-open`), batch change of regions on up to 10 repeaters one at a time with
refusal when there is no answer (Android Tools, PC web Settings), first-start steps "what you can and cannot do" and "Help the network",
settings register (`tools/settings_register.py`), and the Advanced regrouping into **My radio** (name and position, role, frequency and
regions, firmware), **Internet and sharing**, **Messages and sound** and **Tools** on both Android and the PC client.

**Not done:** the one editing pattern (tap a row, change in a sheet or dialog, power warning above the Denmark preset) is not built;
pages keep their existing editors. Not tried on a real phone or from a second PC. No ordinary-host report has been seen on nj01 yet.
