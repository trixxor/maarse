# 0014: The owner of a radio as a signed link to an account

- **Status:** proposed (design note only; nothing is built, no firmware change made)
- **Date:** 2026-12-03

## Context

The guided radio setup asks "Who looks after it?". Today the answer is the **site owner text** on the radio
(`SetSite`, at most 40 bytes: a name or call sign and optionally a contact). It is announced only when the antenna
height is set, it is not proven, and anybody can write any name there, exactly like the radio's name. Nothing links a
radio to the account of the person who set it up. The person said the owner should probably become a **signed link
between radio and account**.

## Idea

A short certificate, made by the account, that says "this radio belongs to me":

```text
signed: "maarse/owner/v1" | account address (16) | radio address (16) | issued unix time (u32)
wire:   account public identity (64) | issued (u32) | signature (64)          = 132 bytes
```

- **Who signs:** the account's master identity, on the master device (the same secret that signs device
  certificates, `maarse-crypto/src/person.rs`). The guide asks the master device for the signature when the radio is
  set up; a linked device that is not the master asks the master.
- **Where it lives:** the radio stores the certificate (one flash record) and gives it out on request (a page request,
  not in every announce: 132 bytes do not fit the 212-byte frame with the rest of an announce). The announce carries
  only a one-byte flag "has an owner certificate".
- **Who verifies:** any host or app that asks for the radio's page: it checks the signature with the public identity
  in the certificate, checks that the radio address in it is the address of the radio it asked, and that the account
  address is the hash of that public identity. The public view of the radio then shows "verified owner: Dennis"
  instead of a claimed text. Without a certificate the owner text stays what it is today: a claim.
- **Revocation:** the account issues a newer certificate for the same radio (higher time) or a revocation with the
  same layout and a flag; the highest time wins, like the device list. A radio that is sold is reset over USB, which
  deletes its certificate. A master that is lost is replaced from the 24 words and re-issues.
- **Administrators:** unchanged. Today the administrator list holds device addresses. A later step could let the radio
  accept every device in the owner's device list, so the guide's "who may manage it from a distance" would follow the
  account instead of a list of four addresses.

## Options

1. Keep the owner as text (today).
2. Signed owner certificate, verified on request (this note).
3. Put the certificate in every announce (rejected: airtime and frame size).

## Cost

- **Firmware:** one stored record (about 140 bytes of flash), a command to set and clear it (about 150 bytes of code in
  the companion protocol) and one reply to a page request. No new crypto: signature checking already exists in
  `maarse-crypto`, but running it on a radio costs stack and the Heltec has under 100 bytes of stack to spare. Radios
  would therefore **store and serve** the certificate and leave checking to hosts and apps. The firmware change must
  be measured with `tools/stack_probe.py` before it is accepted.
- **Hosts and apps:** a way to issue the certificate (master device), to fetch and verify it, and to show it.
- **Protocol:** a new companion command, a new page path, one announce flag; protocol version bump.

## Open questions

- Is one owner enough, or may a radio have an owner and a co-owner (a club)?
- Should "owner" and "may manage from a distance" be the same thing in the end?
- A reader cannot tell a radio with a copied certificate from the real one unless the radio proves it holds its own
  identity key: the certificate names the radio address, and the address is the hash of the radio's public identity,
  so the reader must also run the usual identity challenge with the radio. Is that acceptable for a plain page view?
- What does the public view show for an old radio without a certificate: the claimed text, marked "not verified"?

## Decision

Not made. The setup guide keeps the owner text and says nothing about verification.
