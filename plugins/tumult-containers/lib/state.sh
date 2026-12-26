# Shared steps of the container scripts: the state of a container, and the
# rule of TUMULT_IF_NOT.
# Source it after validate.sh, with CONTAINER, RUNTIME and IF_NOT set:
#   . "$(dirname "$0")/../lib/state.sh"

# Print the state of the container as one word: the State.Status of the
# runtime (running, paused, exited, created, restarting, removing or dead),
# or absent when the runtime has no such container. Any other error of the
# runtime fails, with its message.
container_state() {
    if [ "${RUNTIME}" = podman ]; then
        STATE=$(podman inspect --format '{{.State.Status}}' "${CONTAINER}" 2>&1) || STATE_FAILED=1
    else
        STATE=$(docker inspect --format '{{.State.Status}}' "${CONTAINER}" 2>&1) || STATE_FAILED=1
    fi
    if [ -z "${STATE_FAILED:-}" ]; then
        printf '%s\n' "${STATE}"
        return 0
    fi
    case "${STATE}" in
        # Only these words: "no such host" and "no such file" say that the
        # runtime itself was not found, and nothing about the container.
        *"o such object"*|*"o such container"*)
            echo absent
            return 0
            ;;
    esac
    printf '%s\n' "${STATE}" >&2
    return 1
}

# Succeed, and say so, when IF_NOT lets the action do nothing: the
# container is in one of the states of $1 already (if_not ok or
# ok-or-absent), or it is absent (if_not ok-or-absent). Fail otherwise, so
# the action runs. With if_not fail it never asks the runtime.
# Usage: if nothing_to_do "running"; then exit 0; fi
nothing_to_do() {
    [ "${IF_NOT}" != fail ] || return 1
    NOW=$(container_state) || exit 1
    if [ "${NOW}" = absent ]; then
        [ "${IF_NOT}" = ok-or-absent ] || return 1
        echo "container ${CONTAINER} is absent; nothing to do"
        return 0
    fi
    case " $1 " in
        *" ${NOW} "*)
            echo "container ${CONTAINER} is ${NOW} already; nothing to do"
            return 0
            ;;
    esac
    return 1
}

# With if_not not-$1, succeed, and say so, when the container is in any
# state but $1, the one state the action acts on, or is absent: the
# action has nothing to do. Fail otherwise, so the action runs.
# Usage: if acts_only_when "paused"; then exit 0; fi
acts_only_when() {
    NOW=$(container_state) || exit 1
    [ "${NOW}" != "$1" ] || return 1
    echo "container ${CONTAINER} is ${NOW}, not $1; nothing to do"
}
