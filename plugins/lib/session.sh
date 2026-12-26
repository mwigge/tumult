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
