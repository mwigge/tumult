# The start and the end of a Pumba action. Source it after validate.sh:
#   . "$(dirname "$0")/../lib/pumba.sh"

# The most bytes of the error output of Pumba that a step keeps.
PUMBA_ERRORS_MAX=4000

# pumba_result STATUS ERRORS: write ERRORS, the error output of Pumba, to
# the error output of the step, cut to PUMBA_ERRORS_MAX bytes, so the
# journal says why it failed. Then name a STATUS that is not 0, and return
# it.
pumba_result() {
    if [ -n "$2" ]; then
        printf "%.${PUMBA_ERRORS_MAX}s\n" "$2" >&2
    fi
    if [ "$1" -ne 0 ]; then
        echo "error: pumba exited $1" >&2
    fi
    return "$1"
}

# pumba_needs_the_socket: without a pumba program, an action gives the Docker
# socket to a container that runs Pumba. End the step where Docker is
# reached another way, such as tcp://, before anything asks Docker.
pumba_needs_the_socket() {
    ! command -v pumba >/dev/null 2>&1 || return 0
    case "${DOCKER_HOST:-}" in
        unix://*) ;;
        *://*)
            echo "error: Pumba needs the Docker socket, and DOCKER_HOST reaches Docker over ${DOCKER_HOST%%://*}" >&2
            exit 1
            ;;
    esac
}
