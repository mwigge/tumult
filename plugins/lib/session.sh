# The sessions a bundled script leaves to outlive its step. A script that
# leads a session of its own names it in sessions/ of the folder of the
# run, so Tumult ends it with the run. It loads this file and calls
# claim_session.

# The start time of the process $1, in clock ticks since boot, from
# /proc/$1/stat. Empty where there is no /proc or no such process.
session_start_of() {
    START_OF=""
    [ -r "/proc/$1/stat" ] || return 0
    read -r START_OF 2>/dev/null < "/proc/$1/stat" || return 0
    # After the name in parentheses, the start time is the 20th field.
    START_OF="${START_OF##*) }"
    START_I=0
    while [ "${START_I}" -lt 19 ]; do
        START_OF="${START_OF#* }"
        START_I=$(( START_I + 1 ))
    done
    START_OF="${START_OF%% *}"
}

# Name the session this shell leads in the folder $1: a file named by the
# pid of this shell that holds its start time. Tumult ends the processes
# of the session at the end of the run only while the leader is the
# process that started then, or is gone, so a pid used again is safe.
claim_session() {
    session_start_of "$$"
    printf '%s\n' "${START_OF}" > "${1:?}/$$"
}

# Print the pids of the session $1 whose leader started at $2, one per line:
# each process that is in the session, started no earlier than the leader,
# and has TUMULT_RUN_DIR=$3 in its own environment. A step can write any
# session in a claim, so the claim alone names nobody to signal. Nothing
# while the pid $1 is a process that started at another time. Nothing where
# there is no /proc. It needs the program tr.
session_processes() {
    session_start_of "$1"
    if [ -n "${START_OF}" ] && [ "${START_OF}" != "$2" ]; then
        return 0
    fi
    for OF_STAT in /proc/[0-9]*/stat; do
        read -r OF_LINE 2>/dev/null < "${OF_STAT}" || continue
        OF_LINE="${OF_LINE##*) }"
        # state ppid pgrp session ...
        OF_STATE="${OF_LINE%% *}"
        OF_LINE="${OF_LINE#* }"
        OF_LINE="${OF_LINE#* }"
        OF_LINE="${OF_LINE#* }"
        [ "${OF_LINE%% *}" = "$1" ] || continue
        [ "${OF_STATE}" != Z ] || continue
        OF_PID="${OF_STAT#/proc/}"
        OF_PID="${OF_PID%/stat}"
        session_start_of "${OF_PID}"
        [ -n "${START_OF}" ] && [ "${START_OF}" -ge "$2" ] || continue
        OF_ENV=$({ tr '\0' '\n' < "/proc/${OF_PID}/environ"; } 2>/dev/null) || continue
        case "
${OF_ENV}
" in
            *"
TUMULT_RUN_DIR=$3
"*) echo "${OF_PID}" ;;
        esac
    done
    return 0
}
