#!/bin/sh
# Remove all tc netem rules — rollback action
#
# It succeeds when there is no rule to remove. It fails, with the words of
# tc, when the rules can not be read or a rule is still there.
#
# Environment variables:
#   TUMULT_INTERFACE  - Network interface (default: eth0)
set -eu

INTERFACE="${TUMULT_INTERFACE:-eth0}"

if [ "$(uname -s)" != "Linux" ]; then
    echo "error: tc netem requires Linux" >&2
    exit 1
fi

# Set RULE to the root rule of the interface, empty when it has none. The
# kernel gives its own default the handle 0:, and a rule that was added
# another one.
read_rule() {
    RULE=""
    SHOWN=$(tc qdisc show dev "${INTERFACE}" 2>&1) || {
        echo "error: can not read the tc rules on ${INTERFACE}: ${SHOWN}" >&2
        exit 1
    }
    while IFS= read -r LINE; do
        case "${LINE}" in
            *" 0: "*) ;;
            "qdisc "*" root"*) RULE="${LINE}" ;;
        esac
    done <<EOF
${SHOWN}
EOF
}

read_rule
if [ -z "${RULE}" ]; then
    echo "no tc rule on ${INTERFACE}; nothing to do"
    exit 0
fi

echo "removing the tc rule on ${INTERFACE}: ${RULE}"
tc qdisc del dev "${INTERFACE}" root
read_rule
if [ -n "${RULE}" ]; then
    echo "error: a tc rule is still on ${INTERFACE}: ${RULE}" >&2
    exit 1
fi
echo "tc rules cleared on ${INTERFACE}"
