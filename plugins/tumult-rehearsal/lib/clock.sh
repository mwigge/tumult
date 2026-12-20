#!/bin/sh
# The clock of the rehearsal scripts.

# The time now in epoch milliseconds: to the millisecond where date prints
# nanoseconds (GNU), else to the second.
epoch_ms() {
    NOW=$(date +%s%N)
    case "${NOW}" in
        ''|*[!0-9]*) NOW="$(date +%s)000000" ;;
    esac
    echo $(( NOW / 1000000 ))
}
