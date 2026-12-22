# Shared step of the scripts that remove an iptables rule.

# Whether `iptables -C` found its rule: $1 is its exit status and $2 what
# it said. iptables exits with 1 for a rule that is not there, and says so.
# Any other failure, such as missing rights, does not tell: this prints the
# words of iptables and ends the script, so an undo never takes a rule it
# can not read for one that is gone.
# Usage: SAID=$(iptables -C ... 2>&1) && FOUND=0 || FOUND=$?
#        if rule_found "${FOUND}" "${SAID}"; then iptables -D ...; fi
rule_found() {
    [ "$1" -ne 0 ] || return 0
    case "$1:$2" in
        1:|1:*"matching rule"*|1:*"No chain/target/match"*) return 1 ;;
    esac
    echo "error: can not read whether the rule is there: $2" >&2
    exit 1
}
