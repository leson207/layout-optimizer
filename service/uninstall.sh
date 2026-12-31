#!/bin/sh
# Removes what install.sh installed. Your recording stays.
set -eu
[ "$(id -u)" = 0 ] || { echo "run it with sudo: sudo $0" >&2; exit 1; }
for link in /etc/systemd/system/multi-user.target.wants/kbopt@*.service; do
    if [ -L "$link" ]; then systemctl disable --now "$(basename "$link")"; fi
done
rm -f /etc/systemd/system/kbopt@.service /usr/local/bin/kbopt
systemctl daemon-reload
echo "The service is removed. The recordings are still in /var/lib/kbopt."
