#!/usr/bin/env bash
# =============================================================================
#  Installs Må:rse (the host with its web client) on a Steam Deck, or on any
#  Linux x86-64 PC, for the current user only. No root, no pacman, nothing
#  touches the read-only SteamOS system, and it survives SteamOS updates.
#
#  Run in Desktop Mode (Konsole):
#    curl -fsSL https://raw.githubusercontent.com/trixxor/maarse/main/scripts/install-steamdeck.sh | bash
#  Update later: run the same line again. Remove: bash install-steamdeck.sh --uninstall
#
#  What it installs (all under your home folder):
#    ~/.local/share/maarse/maarse-host      the program (from the newest GitHub release)
#    ~/.local/share/maarse/data             identity, settings, messages
#    ~/.config/systemd/user/maarse-host.service   starts the host when you log in
#    ~/.local/share/applications/maarse.desktop   "Må:rse" in the application menu
#    ~/Desktop/maarse.desktop                     the same shortcut on the desktop
#
#  The web client opens at http://127.0.0.1:<port>. Port 8080 is often taken on a Steam Deck, so the
#  installer uses 8765, or the next free port; an update keeps the port of the earlier install.
#  To choose one yourself: MAARSE_PORT=9000 bash install-steamdeck.sh
# =============================================================================
set -euo pipefail

REPO="trixxor/maarse"
APP=$HOME/.local/share/maarse
BIN=$APP/maarse-host
DATA=$APP/data
UNIT_DIR=$HOME/.config/systemd/user
UNIT=$UNIT_DIR/maarse-host.service
DESKTOP=$HOME/.local/share/applications/maarse.desktop

bold() { printf '\033[1m%s\033[0m\n' "$*"; }
info() { printf '  %s\n' "$*"; }
warn() { printf '\033[33m! %s\033[0m\n' "$*"; }
die() { printf '\033[31mError: %s\033[0m\n' "$*" >&2; exit 1; }

[ "$(id -u)" -ne 0 ] || die "run this as your normal user (on a Steam Deck: user 'deck'), not as root"
[ "$(uname -m)" = x86_64 ] || die "only Linux x86-64 is built (this is $(uname -m))"
command -v systemctl >/dev/null || die "systemd is needed"

if [ "${1:-}" = "--uninstall" ]; then
  bold "Removing Må:rse"
  systemctl --user disable --now maarse-host 2>/dev/null || true
  rm -f "$UNIT" "$DESKTOP" "$BIN" "$(xdg-user-dir DESKTOP 2>/dev/null || echo "$HOME/Desktop")/maarse.desktop"
  systemctl --user daemon-reload 2>/dev/null || true
  info "Program and service removed. Your data is kept in $DATA (delete it by hand if you want it gone)."
  exit 0
fi

bold "Må:rse installer for Steam Deck / Linux"

bold "1/4  Downloading the newest release"
TMP=$(mktemp -d); trap 'rm -rf "$TMP"' EXIT
BASE="https://github.com/$REPO/releases/latest/download"
curl -fsSL "$BASE/maarse-linux-x64.tar.gz" -o "$TMP/maarse-linux-x64.tar.gz" \
  || die "could not download the Linux package from github.com/$REPO (no release with a Linux file yet?)"
curl -fsSL "$BASE/SHA256SUMS-linux" -o "$TMP/SHA256SUMS" || die "could not download the checksum list"
( cd "$TMP" && grep ' maarse-linux-x64.tar.gz$' SHA256SUMS | sha256sum -c --status - ) || die "checksum does not match: download damaged, nothing installed"
info "ok: downloaded and checksum verified"

bold "2/4  Installing"
# Web client port: the one chosen before (update), MAARSE_PORT, or the first free one from 8765.
port_free() { ! (exec 3<>"/dev/tcp/127.0.0.1/$1") 2>/dev/null; }
PORT=${MAARSE_PORT:-}
if [ -z "$PORT" ] && [ -f "$UNIT" ]; then PORT=$(sed -n 's/.*--http 127\.0\.0\.1:\([0-9]*\).*/\1/p' "$UNIT" | head -n1); fi
if [ -z "$PORT" ]; then
  PORT=8765
  while ! port_free "$PORT" && [ "$PORT" -lt 8800 ]; do PORT=$((PORT + 1)); done
fi
URL="http://127.0.0.1:$PORT"
info "web client port: $PORT"
mkdir -p "$APP" "$DATA" "$UNIT_DIR" "$(dirname "$DESKTOP")"
tar -xzf "$TMP/maarse-linux-x64.tar.gz" -C "$TMP" maarse-host
install -m 0755 "$TMP/maarse-host" "$BIN.new" && mv -f "$BIN.new" "$BIN"
info "program: $BIN"

# First install: the same defaults as the Windows app. The host is a client (the radio, if any, is only its
# modem) and joins the open backbone (nj01) so that it reaches the internet part of the network. Done once
# per data folder (marker file), so a later choice in Settings sticks; a person who already chose --peer or
# --public is left alone.
SETTINGS=$DATA/settings.txt
if [ ! -f "$DATA/.installer-defaults" ]; then
  touch "$SETTINGS"
  grep -q '^--role' "$SETTINGS" || echo "--role client" >>"$SETTINGS"
  grep -qE '^--(public|peer)' "$SETTINGS" || echo "--public" >>"$SETTINGS"
  echo "role client and the open backbone chosen at first install" >"$DATA/.installer-defaults"
  info "settings: client role, connected to the open backbone (change it under Settings)"
fi

# Opens the web client in a real web browser. xdg-open alone is not enough on SteamOS: with no browser
# installed it offers the Discover store instead.
cat >"$APP/open-maarse.sh" <<'OPENEOF'
#!/usr/bin/env bash
URL=${1:?address missing}
systemctl --user start maarse-host 2>/dev/null
# Wait until the web client answers (up to 20 s).
HOSTPORT=${URL#http://}
for _ in $(seq 1 40); do
  (exec 3<>"/dev/tcp/${HOSTPORT%%:*}/${HOSTPORT##*:}") 2>/dev/null && break
  sleep 0.5
done
# Flatpak browsers (what the Discover store installs on a Steam Deck), then browsers on the PATH.
if command -v flatpak >/dev/null; then
  APPS=$(flatpak list --app --columns=application 2>/dev/null)
  for id in org.mozilla.firefox com.google.Chrome org.chromium.Chromium com.brave.Browser com.microsoft.Edge com.vivaldi.Vivaldi io.gitlab.librewolf-community; do
    if grep -qx "$id" <<<"$APPS"; then exec flatpak run "$id" "$URL"; fi
  done
fi
for b in firefox google-chrome-stable chromium brave vivaldi; do
  command -v "$b" >/dev/null && exec "$b" "$URL"
done
MSG="Må:rse is running at $URL, but no web browser was found. Install Firefox from Discover (Desktop Mode), then open Må:rse again."
if command -v kdialog >/dev/null; then kdialog --title "Må:rse" --msgbox "$MSG"; else echo "$MSG"; fi
OPENEOF
chmod +x "$APP/open-maarse.sh"
# The Må:rse icon for the shortcuts (the same artwork as the Android launcher icon).
curl -fsSL "https://raw.githubusercontent.com/$REPO/main/maarse-client/icon-512.png" -o "$APP/maarse.png" || warn "could not download the icon (the shortcut gets a plain icon)"

bold "3/4  Service (starts when you log in)"
cat >"$UNIT" <<UNITEOF
[Unit]
Description=Må:rse host
After=network-online.target

[Service]
Type=simple
ExecStart=$BIN --service --data $DATA --http 127.0.0.1:$PORT
# Restart on crashes and on the settings restart (exit code 75).
Restart=on-failure
RestartSec=3

[Install]
WantedBy=default.target
UNITEOF
systemctl --user daemon-reload
systemctl --user enable maarse-host >/dev/null 2>&1
systemctl --user restart maarse-host
sleep 2
if systemctl --user is-active --quiet maarse-host; then info "running"; else warn "the service did not start: journalctl --user -u maarse-host -n 50"; fi
# Keep it running without a login session (Game Mode, after a restart). Harmless if not allowed.
loginctl enable-linger "$USER" 2>/dev/null || true

bold "4/4  Menu entry"
cat >"$DESKTOP" <<DESKEOF
[Desktop Entry]
Type=Application
Name=Må:rse
Comment=LoRa mesh messenger
Exec=$APP/open-maarse.sh $URL
Icon=$APP/maarse.png
Terminal=false
Categories=Network;Chat;
DESKEOF
update-desktop-database "$(dirname "$DESKTOP")" 2>/dev/null || true
info "\"Må:rse\" is in the application menu (Add to Steam works from there)"
# The same shortcut on the desktop: starts the host if needed and opens $URL.
DESKTOP_DIR=$(xdg-user-dir DESKTOP 2>/dev/null || echo "$HOME/Desktop")
if [ -d "$DESKTOP_DIR" ]; then
  cp -f "$DESKTOP" "$DESKTOP_DIR/maarse.desktop"
  chmod +x "$DESKTOP_DIR/maarse.desktop"
  # GNOME needs the shortcut marked as trusted; KDE (SteamOS) does not. Harmless if gio is missing.
  gio set "$DESKTOP_DIR/maarse.desktop" metadata::trusted true 2>/dev/null || true
  info "desktop shortcut: $DESKTOP_DIR/maarse.desktop"
fi

# A USB radio needs access to the serial port. On SteamOS the group is "uucp".
if ! id -nG | tr ' ' '\n' | grep -qxE 'uucp|dialout'; then
  echo
  warn "To use a radio on USB your user must be in the 'uucp' group. Run once (needs your sudo password;"
  warn "set one first with 'passwd' if you have not), then log out and in:"
  warn "  sudo usermod -aG uucp \$USER"
fi

echo
bold "Done. Open $URL or start Må:rse from the menu."
info "Log:    journalctl --user -u maarse-host -f"
info "Update: run the install line again.   Remove: bash install-steamdeck.sh --uninstall"
