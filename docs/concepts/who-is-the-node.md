# Who is the node?

> **Type:** explanation · Read this before you change a setup guide, a connection mode or a role choice. Exact role behavior: [protocol specification, section 5.1](../protocol-spec.md#51-roles-and-forwarding-permission); details and defaults: [GUIDE.md, Roles of a host](../GUIDE.md).

A **node** has an address, sends and receives, and (depending on its role) forwards for others. In Må:rse the node is one of two things, and what a person may choose depends on which.

## The two situations

| Situation | The node is | The radio is | Roles that make sense |
| --- | --- | --- | --- |
| **On this phone / this computer** (the app or `maarse-host`) | the host program | only its LoRa **modem** (antenna): it does not route, announce or choose a role | the **host's** role, the same five as a radio: client (default for a phone), repeater, relay, anchor (default for a computer and a server), auto. An active choice in Settings, never a first-start question |
| **Through my radio only** (Bluetooth or USB, no host) | the **radio** itself | a complete node | the **radio's** role: repeater, relay, auto, anchor, or "my own radio" (client). Set by the radio guide |

One role list: client, repeater, relay, anchor and auto mean the same on a radio and on a host, because the rules for auto and relay are one piece of code in `maarse-core`. What differs is only *who* the node is, and so where the choice is made. A phone that runs the host is a **client** by default: it comes and goes, so nobody can depend on it to forward.

## Rules for setup flows

1. **No step changes the mode as a side effect.** If a person chose "on this phone", a later question about a radio must not switch the phone to "through my radio". Adding a radio to a host means: choose the radio, switch on "use it as the LoRa modem", restart the host. Nothing else.
2. **Ask about roles only when the radio is the node.** The radio guide (name, place, antenna, role) belongs to the radio-as-node path ("Through my radio only", "Through a radio on USB", the "Set up a radio" button). With a host as the node the radio has no role to choose.
3. **Repeater is never the recommended first answer for a phone.** A repeater stays in one place, is on most of the time and has a fixed position.
4. **A server is different again:** it is an anchor, always on, with its own dashboard. Its radio is a modem too.
5. **Android and the PC client change together**. The PC client's "On this computer" is the host-as-node case; "Through a radio on USB" is the radio-as-node case.

## Where this was got wrong once

On 2026-12-05 the first-start step "Do you have a Må:rse radio? Yes, set it up now" switched the phone to radio-as-node and offered *Repeater* as the recommended role, right after the person had chosen "on this phone". Fixed on Android (the radio step now only switches on the modem) and in the PC client (the radio step opens the computer's settings instead of the radio guide).

## Status

`released` in the app; the first-start change is built and installed.
