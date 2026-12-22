#!/bin/sh
# Rollback: remove tumult DNS block entries
# Handles both /etc/hosts entries and iptables rules. It fails, with the
# words of the tool, when an entry or a rule can not be read or removed.
set -eu

MARKER="tumult-dns-block"

# Remove /etc/hosts entries if any. grep exits with 1 for no entry, and
# with more for a file it can not read.
NAMED=""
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
    NAMED=yes
    sed -i.bak '/tumult-dns-block/d' /etc/hosts
    rm -f /etc/hosts.bak
    echo "DNS block entries removed from /etc/hosts"
fi

# Remove the iptables rules with the comment of Tumult, on whatever port
# block-dns took.
if command -v iptables >/dev/null 2>&1 && [ "$(uname -s)" = "Linux" ]; then
    RULES=$(iptables -S OUTPUT 2>&1) || {
        echo "error: can not read the iptables rules: ${RULES}" >&2
        # A block of one name adds no rule, and needs no rights to read them.
        [ -n "${NAMED}" ] || exit 1
        exit 0
    }
    BLOCKS=$(printf '%s\n' "${RULES}" \
        | sed -n '/tumult-dns-block/s/.* -p \([a-z]*\) .*--dport \([0-9]*\) .*/\1 \2/p')
    while read -r PROTO PORT; do
        [ -n "${PORT}" ] || continue
        iptables -D OUTPUT -p "${PROTO}" --dport "${PORT}" -j DROP -m comment --comment "${MARKER}"
        echo "deleted the DNS block rule of ${PROTO} port ${PORT}"
    done <<EOF
${BLOCKS}
EOF
fi

echo "DNS block rollback complete"
