# How to install Må:rse on a Steam Deck

> **Type:** how-to · **Goal:** run the Må:rse host and its web client on a Steam Deck (or any Linux x86-64 PC) without root · **Assumes:** Desktop Mode, internet, and a GitHub release that contains `maarse-linux-x64.tar.gz`.

SteamOS has a read-only system and no `pacman` for ordinary use, so the installer works in your home folder only and survives SteamOS updates.

1. Switch to Desktop Mode and open Konsole.
2. Run:

   ```text
   curl -fsSL https://raw.githubusercontent.com/trixxor/maarse/main/scripts/install-steamdeck.sh | bash
   ```

3. Open **Må:rse** from the desktop shortcut or the application menu, or go to the address the installer prints (`http://127.0.0.1:8765`, or the next free port: 8080 is often taken on a Steam Deck). To choose a port yourself, run the installer with `MAARSE_PORT=9000` in front; an update keeps the port. The shortcut starts the host if it is not running and opens the browser on it. To use it in Game Mode, right-click the menu entry and choose *Add to Steam*.

What it does: downloads the newest release, checks the SHA-256 checksum, installs `~/.local/share/maarse/maarse-host`, keeps data in `~/.local/share/maarse/data`, and starts the host as a systemd user service (`maarse-host`) when you log in.

**USB radio.** Your user must be in the `uucp` group: run `sudo usermod -aG uucp $USER` once (set a password first with `passwd`), then log out and in. Bluetooth and Wi-Fi radios need nothing.

**Update:** run the same line again. **Remove:** `bash install-steamdeck.sh --uninstall` (your data stays until you delete it).

**Log:** `journalctl --user -u maarse-host -f`.

**Status:** not tested on a real Steam Deck. The checksum comes from the same release as the file, so it detects a damaged download but does not prove who built it; the release also carries a signed `SHA256SUMS-linux` for later verification. The Linux release job (`linux` in `release.yml`) has not run yet: it needs a new release tag.
