#!/bin/sh
# Rollback: remove tumult DNS redirect entries from /etc/hosts
# It fails when the file can not be read or written.
set -eu

MARKER="tumult-dns-redirect"

# grep exits with 1 for no entry, and with more for a file it can not read.
HOSTS=1
if [ -e /etc/hosts ]; then
    HOSTS=0
    grep -q "${MARKER}" /etc/hosts || HOSTS=$?
fi
if [ "${HOSTS}" -gt 1 ]; then
    echo "error: can not read /etc/hosts" >&2
    exit 1
fi

if [ "${HOSTS}" -eq 0 ]; then
    # Remove lines containing our marker
    sed -i.bak '/tumult-dns-redirect/d' /etc/hosts
    rm -f /etc/hosts.bak
    echo "DNS redirect entries removed"
else
    echo "no redirect entries found"
fi
