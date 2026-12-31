#!/bin/sh
# Installs the kbopt recorder as a systemd service, or updates it. On Arch, use the package instead.
#   sudo service/install.sh [recordings you already have...]
set -eu
die() { echo "error: $*" >&2; exit 1; }

here=$(cd "$(dirname "$0")" && pwd)
bin="$here/../kbopt"
[ "$(id -u)" = 0 ] || die "run it with sudo: sudo $0"
user=${SUDO_USER:-}
[ -n "$user" ] && [ "$user" != root ] || die "run it with sudo from your own account, so that it knows whose typing to record"
[ -d /run/systemd/system ] || die "this computer does not run systemd"
getent group input >/dev/null || die "there is no 'input' group, which the service needs to read the keyboard"
[ ! -e /usr/bin/kbopt ] || die "the kbopt package is installed; use: sudo systemctl enable --now kbopt@$user"
[ -f "$bin" ] || die "$bin is missing; build it with 'cargo build --release' and copy target/release/kbopt there"
"$bin" help >/dev/null || die "$bin does not run on this computer; build it yourself (see README.md)"

service="kbopt@$user.service"
data="/var/lib/kbopt/$user"
old="$(getent passwd "$user" | cut -d: -f6)/.local/share/kbopt/keys.tsv"

# Version 0.4 had one fixed service and kept the recording in the home folder.
if [ -e /etc/systemd/system/kbopt.service ]; then
    systemctl disable --now kbopt.service
    rm -f /etc/systemd/system/kbopt.service
    [ $# -gt 0 ] || [ ! -e "$old" ] || set -- "$old"
fi
systemctl stop "$service" 2>/dev/null || true

if [ $# -gt 0 ]; then
    if [ -e "$data/keys.tsv" ]; then
        echo "note: $data/keys.tsv exists already, so the older files were not added"
    else
        install -d -m 755 /var/lib/kbopt
        install -d -m 700 -o "$user" "$data"
        "$bin" merge "$data/keys.tsv" "$@"
        chown "$user:" "$data/keys.tsv"
    fi
fi

install -m 755 "$bin" /usr/local/bin/kbopt
sed 's|/usr/bin/kbopt|/usr/local/bin/kbopt|' "$here/kbopt@.service" > /etc/systemd/system/kbopt@.service
chmod 644 /etc/systemd/system/kbopt@.service
if command -v restorecon >/dev/null; then restorecon /usr/local/bin/kbopt /etc/systemd/system/kbopt@.service || true; fi
systemctl daemon-reload
systemctl enable "$service"
systemctl start "$service"
sleep 2
if ! systemctl is-active --quiet "$service"; then
    journalctl -u "$service" -n 15 --no-pager >&2 || true
    die "the service did not start; the lines above say why"
fi
command -v notify-send >/dev/null || echo "note: install notify-send (package libnotify or libnotify-bin) to see a message when you pause"
echo "
The recorder is running and starts with the computer.
  check:      kbopt status
  pause:      Ctrl+Alt+Shift+P, and again to resume
  messages:   journalctl -u $service
  recording:  $data/keys.tsv
  remove:     sudo $here/uninstall.sh"
