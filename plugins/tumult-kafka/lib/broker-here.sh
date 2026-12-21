# Whether the broker of partition-broker.sh is on this machine. Source it
# after BROKER_IP is set and checked.

# The addresses split on purpose; no file name patterns.
set -f

# Fail unless BROKER_IP is an address of this machine: the rules filter
# the traffic of the machine they are on, so they partition the broker
# only on the broker's own machine.
require_broker_here() {
    ADDRESSES=$(ip -o addr show | awk '{ split($4, address, "/"); print address[1] }')
    for ADDRESS in ${ADDRESSES}; do
        [ "${ADDRESS}" = "${BROKER_IP}" ] && return 0
    done
    echo "error: TUMULT_BROKER_IP ${BROKER_IP} is not an address of this machine;" >&2
    echo "  run the step on the machine of the broker" >&2
    exit 1
}
