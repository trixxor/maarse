# Project rules

## Language: English only

Everything written from now on must be in English:

- code comments and doc comments
- identifiers (functions, types, variables, modules)
- log messages, error messages and CLI help
- UI text in the web client, Android app and firmware display
- CLI flags, data file and folder names
- documentation (README, docs/, compare.md, reports)
- commit messages and PR descriptions
- test names and test output

Existing Danish text is left as it is until the planned translation job
converts the whole repository, including file names, CLI flags and data
files. Do not mix languages inside a new function or file: new code next to
Danish code is still written in English.

## Development stage: newest version only

Må:rse is in development and has not been given to ordinary users. Develop and
test only with the newest firmware (and the newest host and apps). Ignore older
versions: no mixed-version, upgrade or rollback tests, no comparison runs on
older builds and no compatibility work for them, unless the user asks.

## Product name: Må:rse

The product is called **Må:rse**, with the å and the colon. Use that spelling
everywhere a person reads the name: installer and wizard text, Apps list and
uninstall entry, shortcut and menu labels where Windows allows it, service
display name, version information of the exe files, window titles, dialogs,
tray tooltips, web client, Android app, firmware display and documentation.

Write **Maarse** only where å or `:` cannot be used: file and folder names
(for example `C:\Program Files\Maarse`, shortcut file names, `maarse.exe`),
service and registry key names, identifiers, URLs, repository and package
names. Never shorten the visible product name to "Maarse" just because it is
easier to type.

## Commits

Do not add `Co-Authored-By: Claude` or any other Claude attribution
(Claude-Session line, "Generated with Claude Code") to commit messages or
PR descriptions.

## Android app and PC web client stay level

Every user-facing change in the Android app must also be made in the PC
host's web client (maarse-client, served by maarse-host), and the other way
round, in the same piece of work, without being asked. Before reporting a
feature as done, check both; say plainly if one side is not done.

## Messages stay, also in the car

Messaging is a core part of Må:rse on every surface. In the car (Android Auto)
the message list, reading aloud, replying and quick replies stay in every
build, including a public one. Never remove or hide messaging to satisfy a
store rule or to simplify; if a rule stands in the way, say so and let the
user decide.

## Setup flows: who is the node

Before you change or add a setup guide, a connection mode, a role choice or any
first-start step, read [docs/concepts/who-is-the-node.md](docs/concepts/who-is-the-node.md).
When the phone or computer is the node, the radio is only its modem and has no
role to choose. No step may switch the mode as a side effect. Check Android and
the PC client together.

## Documentation updates

Apply the [documentation synchronization rule in AGENTS.md](AGENTS.md) whenever changing behavior, defaults, deployment, security, protocols or compatibility.
