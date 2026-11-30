# 0012: War driving measurements are open data on a Må:rse server

- **Status:** accepted; the server and the phone's measuring are in the working copy, upload and the public map are
  not built
- **Date:** 2026-11-29

## Context

Coverage is best measured by many people driving around. A coverage map that only its maker sees helps nobody else.

## Options

1. The app sends points to a server over HTTPS.
2. Points travel through the mesh to a server node (uses airtime on a shared band).
3. People upload a file on a web page (few would).

## Decision

Option 1, to nj01. Everything uploaded is public and free to use (CC0). A person starts every trip and is warned
first; war driving never starts by itself. A contributor may take a nickname for a top list. Ownership of one's data
is a random secret on the device, not an account or a signature. Only repeaters and anchors are recorded, never a
person's radio.

## Consequences

- A published trip shows where somebody has been. Dates are published without the time of day, and points carry no
  contributor, but an unusual equipment note links a person's points.
- Upload is open, so invented data cannot be prevented, only limited and removed.
- Losing the device loses the ability to delete one's data oneself.

## Evidence

[Design](../superpowers/specs/2026-11-29-war-driving-online-design.md);
[requests and limits](../reference/war-driving-api.md); `maarse-host/src/wardriving/`.
