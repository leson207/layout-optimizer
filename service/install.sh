#!/bin/sh
# Installs the kbopt recorder as a systemd service, or updates it.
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
[ -f "$bin" ] || die "$bin is missing; build it with 'cargo build --release' and copy target/release/kbopt there"
"$bin" help >/dev/null || die "$bin does not run on this computer; build it yourself (see README.md)"

uid=$(id -u "$user")
home=$(getent passwd "$user" | cut -d: -f6)
data="$home/.local/share/kbopt"
case $data in *[!A-Za-z0-9/._-]*) die "cannot handle the characters in $data" ;; esac
as_user() { runuser -u "$user" -- "$@"; }

as_user mkdir -p "$data"
as_user chmod 700 "$data"
if [ $# -gt 0 ]; then
    if [ -e "$data/keys.tsv" ]; then
        echo "note: $data/keys.tsv exists already, so the files you gave were not added"
    else
        # Read as root, because older recordings may belong to root; the result goes to you.
        "$bin" merge "$data/keys.tsv" "$@"
        chown "$user:" "$data/keys.tsv"
    fi
fi

unit=/etc/systemd/system/kbopt.service
if [ -e "$unit" ]; then
    grep -q "^User=$user\$" "$unit" || die "the service is already installed for another user; run uninstall.sh first"
    systemctl stop kbopt.service
fi
install -m 755 "$bin" /usr/local/bin/kbopt
sed -e "s|@USER@|$user|g" -e "s|@UID@|$uid|g" -e "s|@DATA@|$data|g" "$here/kbopt.service" > "$unit"
chmod 644 "$unit"
if command -v restorecon >/dev/null; then restorecon /usr/local/bin/kbopt "$unit" || true; fi
systemctl daemon-reload
systemctl enable kbopt.service
systemctl start kbopt.service
sleep 2
if ! systemctl is-active --quiet kbopt.service; then
    journalctl -u kbopt.service -n 15 --no-pager >&2 || true
    die "the service did not start; the lines above say why"
fi
command -v notify-send >/dev/null || echo "note: install notify-send (package libnotify or libnotify-bin) to see a message when you pause"
echo "
The recorder is running and starts whenever you log in.
  check:      kbopt status
  pause:      Ctrl+Alt+Shift+P, and again to resume
  messages:   journalctl -u kbopt
  recording:  $data/keys.tsv
  remove:     sudo $here/uninstall.sh"
