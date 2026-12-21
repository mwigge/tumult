#!/bin/sh
# Probe: how long the system takes to start a shell that does nothing
# Outputs: whole milliseconds. A loaded CPU makes it slower. Linux only:
# it needs the nanoseconds of GNU date, and fails with a message elsewhere.
set -eu

# The time now in nanoseconds, from a date that prints them (GNU).
nanoseconds() {
    NOW=$(date +%s%N)
    case "${NOW}" in
        ''|*[!0-9]*)
            echo "error: date gives no nanoseconds on this system" >&2
            exit 1
            ;;
    esac
    echo "${NOW}"
}

START=$(nanoseconds)
sh -c true
END=$(nanoseconds)
echo $(( (END - START) / 1000000 ))
