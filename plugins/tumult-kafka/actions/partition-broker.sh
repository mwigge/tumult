#!/bin/sh
# Network partition a Kafka broker from other brokers via iptables. Runs on
# the machine of the broker, and fails when TUMULT_BROKER_IP is not one of
# its addresses. The rules drop the Kafka traffic both ways between
# TUMULT_BROKER_IP and each address of TUMULT_CLUSTER_IPS: connections
# the peers open to the broker's port and connections the broker opens to
# the peers' port, with their answers. Nothing else is dropped.
# Requires root/sudo. Linux only.
#
# Environment variables:
#   TUMULT_BROKER_IP     - IP of the broker to partition (required)
#   TUMULT_CLUSTER_IPS   - Comma-separated IPs of other brokers (required)
#   TUMULT_KAFKA_PORT    - Kafka port (default: 9092)
set -eu
# No file name expansion: TUMULT_CLUSTER_IPS is split on ',' below, and a
# '*' or a '?' in it must stay text that the check refuses.
set -f

. "$(dirname "$0")/../../lib/validate.sh"

BROKER_IP="${TUMULT_BROKER_IP:?TUMULT_BROKER_IP is required}"
CLUSTER_IPS="${TUMULT_CLUSTER_IPS:?TUMULT_CLUSTER_IPS is required}"
KAFKA_PORT="${TUMULT_KAFKA_PORT:-9092}"

validate_integer "TUMULT_KAFKA_PORT" "${KAFKA_PORT}"

# IP addresses: IPv4/IPv6 characters only (digits, hex letters, '.', ':').
case "${BROKER_IP}" in
    ''|*[!0-9a-fA-F.:]*)
        echo "error: TUMULT_BROKER_IP contains invalid characters: '${BROKER_IP}'" >&2
        echo "  allowed: digits, hex letters, '.', ':'" >&2
        exit 1
        ;;
esac

# Validate every cluster IP before any iptables rule is added.
# The list splits on its commas on purpose (set -f is on above).
OLD_IFS="$IFS"
IFS=','
for IP in ${CLUSTER_IPS}; do
    IP=$(echo "${IP}" | tr -d ' ')
    case "${IP}" in
        ''|*[!0-9a-fA-F.:]*)
            echo "error: TUMULT_CLUSTER_IPS contains invalid IP: '${IP}'" >&2
            echo "  allowed: digits, hex letters, '.', ':'" >&2
            exit 1
            ;;
    esac
done
IFS="$OLD_IFS"

if ! command -v iptables >/dev/null 2>&1; then
    echo "error: iptables not found" >&2
    exit 1
fi

. "$(dirname "$0")/../../lib/iptables.sh"
. "$(dirname "$0")/../lib/partition.sh"
. "$(dirname "$0")/../lib/broker-here.sh"

require_broker_here

echo "partitioning broker ${BROKER_IP} from cluster"
add_partition
echo "broker ${BROKER_IP} partitioned from cluster"
