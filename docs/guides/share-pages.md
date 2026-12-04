# Share pages from a computer or phone

> **Type:** how-to · **Status:** built in the working copy (host, PC web client, Android); not released

A Må:rse node can share pages (`maarse://`, written in `.mu` files) with the network. Since 2026-12-05 **only a node with
a role that carries traffic for others shares them: Repeater, Relay or Anchor.** A client, for example a phone that comes
and goes, neither answers page requests nor announces that it has pages, because nobody can depend on it.

1. Give the node the role Repeater or Anchor: PC client Settings > Radios, role and regions; Android Me > Advanced >
   My radio > Role, frequency and regions. An ordinary PC host is an anchor by default; a phone is a client until you
   choose otherwise.
2. Open **Share pages** (PC client Settings; Android Me > Advanced > Internet and sharing). The top line says whether the
   node is sharing, needs a role, or is switched off with `--no-pages`.
3. Create `index.mu` with **New page**, write the page and Save. With an `index.mu` and a role, the node announces that
   it shares pages and others can open them.

The pages live in the `pages` folder of the data folder. Pictures and other files are added there by hand; the page
editor edits `.mu` files. The page language is described in `docs/site/pages.html`.

The status is also at `GET /api/pages/status` (`sharing`, `needs_role`, `off`) and the files at `/api/pages/files` and
`/api/pages/file` (the same ones the server dashboard uses).
