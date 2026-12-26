#!/bin/sh
# Rollback: remove the iptables DROP rules added by partition-host.sh
# Requires root/sudo. Linux only. Safe to run again: a rule that is not
# there is not an error. It fails, with the words of iptables, when a rule
# can not be read or removed.
#
# Environment variables (same inputs as partition-host.sh):
#   TUMULT_TARGET_IP   - IP address that was partitioned (required)
#   TUMULT_DIRECTION   - Block direction used: both, ingress, egress (default: both)
set -eu

TARGET_IP="${TUMULT_TARGET_IP:?TUMULT_TARGET_IP is required}"
DIRECTION="${TUMULT_DIRECTION:-both}"

if [ "$(uname -s)" != "Linux" ]; then
    echo "error: iptables requires Linux" >&2
    exit 1
fi

if ! command -v iptables >/dev/null 2>&1; then
    echo "error: iptables not found" >&2
    exit 1
fi

. "$(dirname "$0")/../../lib/iptables.sh"

# Run iptables with the command $1 on the rule of the chain $2 that drops the
# packets of the address after $3 (-s or -d).
the_rule() {
    iptables "$1" "$2" "$3" "${TARGET_IP}" -j DROP -m comment --comment "tumult-partition"
}

remove_drop_rule() {
    remove_rule "$1" "$2"
    if [ "${REMOVED}" -gt 0 ]; then
        echo "deleted ${REMOVED} $1 drop rules for ${TARGET_IP}"
    fi
}

case "${DIRECTION}" in
    both)
        remove_drop_rule INPUT -s
        remove_drop_rule OUTPUT -d
        ;;
    ingress)
        remove_drop_rule INPUT -s
        ;;
    egress)
        remove_drop_rule OUTPUT -d
        ;;
    *)
        echo "error: TUMULT_DIRECTION must be 'both', 'ingress', or 'egress'" >&2
        exit 1
        ;;
esac

echo "partition rollback complete for ${TARGET_IP}"
