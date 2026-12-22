# Shared steps of the scripts that remove an iptables rule.

# Whether `iptables -C` found its rule: $1 is its exit status and $2 what
# it said. iptables exits with 1 for a rule that is not there, and says so.
# Any other failure, such as missing rights, does not tell: this prints the
# words of iptables and ends the script, so an undo never takes a rule it
# can not read for one that is gone.
# Usage: SAID=$(iptables -C ... 2>&1) && FOUND=0 || FOUND=$?
#        rule_found "${FOUND}" "${SAID}"
rule_found() {
    [ "$1" -ne 0 ] || return 0
    case "$1:$2" in
        1:|1:*"matching rule"*|1:*"No chain/target/match"*) return 1 ;;
    esac
    echo "error: can not read whether the rule is there: $2" >&2
    exit 1
}

# Remove every copy of a rule: a fault that was added twice left it twice.
# $1 is iptables, or a function that runs it: it gets -C or -D, and then the
# other arguments. A rule that is not there is not an error. It ends the
# script when a copy can not be read or removed, or when copies remain
# after 100 removals. REMOVED is the number of the copies it removed.
# Usage: remove_rule iptables INPUT -s ADDRESS -j DROP
remove_rule() {
    RULE="$1"
    shift
    REMOVED=0
    while :; do
        SAID=$("${RULE}" -C "$@" 2>&1) && FOUND=0 || FOUND=$?
        rule_found "${FOUND}" "${SAID}" || return 0
        if [ "${REMOVED}" -ge 100 ]; then
            echo "error: the rule is still there after ${REMOVED} removals" >&2
            exit 1
        fi
        "${RULE}" -D "$@" || exit 1
        REMOVED=$(( REMOVED + 1 ))
    done
}
