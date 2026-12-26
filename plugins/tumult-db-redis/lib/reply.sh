# What the server answered to a command. redis-cli prints an error reply and
# exits 0, so a script has to read the reply. This file starts no program and
# reads no variable of a step: a script that reaches a server by its address
# only sources this one, and not redis.sh, which can reach a container. Usage:
#   . "$(dirname "$0")/../lib/reply.sh"

# Fail unless the reply $1 is one of a command that was done: OK, or a number.
redis_took() {
    case "$1" in
        OK|'(integer) '[0-9]*) return 0 ;;
        ''|*[!0-9]*)
            echo "error: Redis did not do it. It says: $1" >&2
            exit 1
            ;;
    esac
}
