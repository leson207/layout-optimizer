#!/bin/sh
# Removes the kbopt service and program. Your recording stays.
set -eu
[ "$(id -u)" = 0 ] || { echo "run it with sudo: sudo $0" >&2; exit 1; }
unit=/etc/systemd/system/kbopt.service
data=
if [ -e "$unit" ]; then
    data=$(sed -n 's/^ReadWritePaths=//p' "$unit")
    systemctl disable --now kbopt.service
    rm -f "$unit"
    systemctl daemon-reload
fi
rm -f /usr/local/bin/kbopt
echo "The service is removed."
if [ -n "$data" ]; then echo "Your recording is still in $data. To delete it: rm -r $data"; fi
