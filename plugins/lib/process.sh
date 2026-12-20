# Shared rules of the scripts that signal processes. A script loads it
# after validate.sh.
#
# A step never signals pid 0 or 1, Tumult, the parent of Tumult, or a
# process that Tumult started. Tumult starts each script itself, so the
# parent of the script ($PPID, which the shell sets) is Tumult. On a remote
# host the parent is the shell of the SSH session, which is kept the same
# way.

# Print the pids that a step may never signal: Tumult, its parent and every
# process below Tumult, one per line. The table of `ps` holds digits only.
tumult_tree() {
    ps -A -o pid= -o ppid= | awk -v top="${PPID}" '
        { parent[$1] = $2 }
        END {
            keep[top] = 1
            if (top in parent) keep[parent[top]] = 1
            grew = 1
            while (grew) {
                grew = 0
                for (pid in parent) {
                    if (!(pid in keep) && (parent[pid] in keep) && parent[pid] != parent[top]) {
                        keep[pid] = 1
                        grew = 1
                    }
                }
            }
            for (pid in keep) print pid
        }'
}

# Refuse a pid that a step may never signal.
# Usage: refuse_pid_of_tumult "TUMULT_PID" "$PID"
refuse_pid_of_tumult() {
    if [ "$2" -le 1 ]; then
        echo "error: $1 may not be 0 or 1, got: '$2'" >&2
        exit 1
    fi
    case "
$(tumult_tree)
" in
        *"
$2
"*)
            echo "error: $1 names Tumult or a process that Tumult started, got: '$2'" >&2
            exit 1
            ;;
    esac
}

# Print the pids that pgrep finds for the whole name of a process, or with
# -f for a pattern, without the pids that a step may never signal, one per
# line.
# Usage: matching_pids name|pattern "$VALUE"
matching_pids() {
    PROTECTED="
$(tumult_tree)
"
    if [ "$1" = pattern ]; then
        FOUND="$(pgrep -f -- "$2" || true)"
    else
        FOUND="$(pgrep -x -- "$(literal_process_name "$2")" || true)"
    fi
    printf '%s\n' "${FOUND}" | while IFS= read -r PID; do
        case "${PID}" in
            ''|*[!0-9]*|0|1) continue ;;
        esac
        case "${PROTECTED}" in
            *"
${PID}
"*) continue ;;
        esac
        printf '%s\n' "${PID}"
    done
}

# Send SIGNAL to each pid of PIDS, one per line, and say which.
# Usage: signal_pids "$SIGNAL" "$PIDS"
signal_pids() {
    printf '%s\n' "$2" | while IFS= read -r PID; do
        [ -n "${PID}" ] || continue
        echo "signal ${1} to PID ${PID}"
        kill -s "$1" "${PID}"
    done
}

# Print the pids a name or a pattern selects, or refuse: when none is
# found, and when more than LIMIT are found.
# Usage: pids_to_signal name|pattern "$VALUE" "$LIMIT"
pids_to_signal() {
    SELECTED="$(matching_pids "$1" "$2")"
    if [ -z "${SELECTED}" ]; then
        echo "no processes found matching $1 '$2'" >&2
        exit 1
    fi
    FOUND_COUNT="$(printf '%s\n' "${SELECTED}" | wc -l | tr -d ' ')"
    if [ "${FOUND_COUNT}" -gt "$3" ]; then
        echo "error: $1 '$2' matches ${FOUND_COUNT} processes, more than ${3}; the step can give a count to signal more" >&2
        exit 1
    fi
    printf '%s\n' "${SELECTED}"
}
