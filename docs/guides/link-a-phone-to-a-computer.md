# How to link a phone or another browser to my computer

> **Type:** how-to guide · The computer runs Må:rse (maarse-host). The phone or browser follows it. Same network or your VPN only.
> **Status:** working copy (not released). The host side is unit-tested and was driven with curl; the PC web client and
> the Android app were built but **not tried with a real phone and computer yet**.

## Link

1. On the computer: **Settings › Account and devices › Phones and computers that follow this computer › Add a device**.
   A six-digit code and a QR code appear. They last two minutes and work once.
2. On the phone: **How this phone connects › My home computer**. The computer is found on the network
   ("Found on this network"). Choose it, type the code, press **Link to this computer**.
   In another browser: open the computer's address, choose **Connect to maarse-host**, type the address and the code.
3. The computer shows the new device in the list at once.

The phone or browser now has a key of its own. Nobody typed an address or a key.

## Remove a device

On the computer, in the same list, choose **Remove** next to the device. It is shut out at once; the other devices
are not touched. The phone shows that it can no longer connect.

## If the computer is not found

- Guest Wi-Fi and some VPNs block the multicast that finding needs. Use **Type the address and key instead**; the
  address is the computer's, for example `192.168.1.20:8080`.
- The computer must listen on the network (`--http 0.0.0.0:8080` or the web address setting) and must not have
  **Do not let phones find this computer** (`--no-lan-announce`) ticked.
- The emergency access key is in `access-key.txt` in the data folder. It lets in any device that has it, so keep it
  for a server or for when pairing fails.

## Limits

At most 8 devices per computer. Only the same network or a VPN. The key travels in the clear over HTTP on the local
network; use HTTPS in front for anything beyond a home network. See
[ADR 0017](../decisions/0017-each-device-gets-its-own-key.md).
