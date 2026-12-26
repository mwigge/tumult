# The iptables rules of a Kafka partition, shared by partition-broker.sh
# and its rollback. Source it after validate.sh and iptables.sh, and after
# BROKER_IP, CLUSTER_IPS and KAFKA_PORT are set and checked.
#
# Between the broker and each peer the partition drops four kinds of
# packets on the Kafka port: a connection the peer opens to the broker,
# the broker's answer, a connection the broker opens to the peer, and the
# peer's answer. Each rule carries the comment "tumult-kafka-partition",
# so a removal touches only the rules Tumult added.

# The lists below split on purpose; no file name patterns.
set -f

PARTITION_COMMENT="tumult-kafka-partition"

# Run iptables with the command $1 (-A, -C or -D) on the rule of chain $2
# between the broker and the peer $3, with $4 being --dport or --sport.
partition_rule() {
    if [ "$2" = "INPUT" ]; then
        iptables "$1" INPUT -s "$3" -d "${BROKER_IP}" -p tcp "$4" "${KAFKA_PORT}" \
            -j DROP -m comment --comment "${PARTITION_COMMENT}"
    else
        iptables "$1" OUTPUT -s "${BROKER_IP}" -d "$3" -p tcp "$4" "${KAFKA_PORT}" \
            -j DROP -m comment --comment "${PARTITION_COMMENT}"
    fi
}

# Run iptables with the command $1 on the rule $2 (1 to 4, in the order
# above) between the broker and the peer $3.
partition_rule_number() {
    case "$2" in
        1) partition_rule "$1" INPUT "$3" --dport ;;
        2) partition_rule "$1" OUTPUT "$3" --sport ;;
        3) partition_rule "$1" OUTPUT "$3" --dport ;;
        4) partition_rule "$1" INPUT "$3" --sport ;;
    esac
}

# Run iptables with the command $1 on the rule $2 (1 or 2) an older
# partition-broker added for the peer $3, which names no broker address.
older_partition_rule() {
    if [ "$2" = "1" ]; then
        iptables "$1" INPUT -s "$3" -p tcp --dport "${KAFKA_PORT}" \
            -j DROP -m comment --comment "${PARTITION_COMMENT}"
    else
        iptables "$1" OUTPUT -d "$3" -p tcp --sport "${KAFKA_PORT}" \
            -j DROP -m comment --comment "${PARTITION_COMMENT}"
    fi
}

# The peers of CLUSTER_IPS, one a line, without spaces.
partition_peers() {
    printf '%s\n' "${CLUSTER_IPS}" | tr ',' '\n' | tr -d ' '
}

# Add the four rules for each peer. When one can not be added, remove every
# rule of the set and fail: the partition is all of it or none of it.
add_partition() {
    for PEER in $(partition_peers); do
        for N in 1 2 3 4; do
            if ! partition_rule_number -A "${N}" "${PEER}"; then
                echo "error: could not add the partition rule ${N} for ${PEER}; removing the rules" >&2
                remove_partition
                exit 1
            fi
        done
        echo "  blocked Kafka traffic both ways between ${PEER} and ${BROKER_IP}:${KAFKA_PORT}"
    done
}

# Run iptables with the command $1 on a rule for the peer $4: the rule $3 of
# the set of now, or of the set of an older version, as $2 says.
the_rule() {
    if [ "$2" = now ]; then
        partition_rule_number "$1" "$3" "$4"
    else
        older_partition_rule "$1" "$3" "$4"
    fi
}

# Remove each copy of each rule of the set, and of each rule an older
# version added. A rule that is not there is not an error. One that can not
# be read or removed is, with the words of iptables.
remove_partition() {
    for PEER in $(partition_peers); do
        for N in 1 2 3 4; do
            remove_rule now "${N}" "${PEER}"
        done
        for N in 1 2; do
            remove_rule older "${N}" "${PEER}"
        done
    done
}
