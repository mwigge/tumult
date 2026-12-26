#!/bin/sh
# Shared input validation functions for Tumult script plugins.
# Source this file from a script in the actions/ or probes/ folder of a plugin:
#   . "$(dirname "$0")/../../lib/validate.sh"
# So this lib folder must sit next to the plugin folder. Copy it with a
# plugin (see "Shared checks" in docs/plugins/authoring-guide.md).

# Validate that a value is a safe SQL identifier (alphanumeric + underscores + dots)
# Usage: validate_identifier "TUMULT_PG_DATABASE" "$DATABASE"
validate_identifier() {
    VAR_NAME="$1"
    VALUE="$2"
    # A case pattern reads the whole value. grep would read it line by line
    # and take a value whose first line alone is an identifier.
    case "${VALUE}" in
        ''|[!a-zA-Z_]*|*[!a-zA-Z0-9_.]*)
            echo "error: ${VAR_NAME} contains invalid characters: '${VALUE}'" >&2
            echo "  allowed: letters, digits, underscores, dots" >&2
            exit 1
            ;;
    esac
}

# Validate that a value is a positive integer
# Usage: validate_integer "TUMULT_TIMEOUT" "$TIMEOUT"
validate_integer() {
    VAR_NAME="$1"
    VALUE="$2"
    case "${VALUE}" in
        ''|*[!0-9]*)
            echo "error: ${VAR_NAME} must be a positive integer, got: '${VALUE}'" >&2
            exit 1
            ;;
    esac
}

# Validate that a value is a positive number (integer or float)
# Usage: validate_number "TUMULT_LATENCY_MS" "$LATENCY_MS"
validate_number() {
    VAR_NAME="$1"
    VALUE="$2"
    # Must match: integer (123) or decimal (1.5) — no multiple dots, no leading/trailing dot alone
    # A case pattern reads the whole value, a second line too.
    case "${VALUE}" in
        ''|*[!0-9.]*|.*|*.|*.*.*)
            echo "error: ${VAR_NAME} must be a number, got: '${VALUE}'" >&2
            exit 1
            ;;
    esac
}

# Validate that a value is one of an allowed set
# Usage: validate_enum "TUMULT_RUNTIME" "$RUNTIME" "docker podman"
validate_enum() {
    VAR_NAME="$1"
    VALUE="$2"
    ALLOWED="$3"
    # ALLOWED is the fixed list of words of the script that calls this. A
    # value is one of them when it holds no blank and is one whole word of
    # the list: the list is not split, so no word of it names files.
    case "${VALUE}" in
        ''|*[[:space:]]*) ;;
        *)
            case " ${ALLOWED} " in
                *" ${VALUE} "*) return 0 ;;
            esac
            ;;
    esac
    echo "error: ${VAR_NAME} must be one of: ${ALLOWED}, got: '${VALUE}'" >&2
    exit 1
}

# Validate that a value is a plain file path: letters, digits, '_', '.', '/'
# and '-', and no '-' first
# Usage: validate_path "TUMULT_BACKUP_PATH" "$BACKUP_PATH"
validate_path() {
    VAR_NAME="$1"
    VALUE="$2"
    case "${VALUE}" in
        ''|-*|*[!a-zA-Z0-9_./-]*)
            echo "error: ${VAR_NAME} must be a plain file path, got: '${VALUE}'" >&2
            echo "  allowed: letters, digits, '_', '.', '/', '-' (not first)" >&2
            exit 1
            ;;
    esac
}

# Validate that a value is a host name or an IP address: letters, digits,
# '.', '-', '_' and ':', and no '-' first, so that no tool reads it as an option
# Usage: validate_host "TUMULT_TARGET_HOST" "$TARGET"
validate_host() {
    VAR_NAME="$1"
    VALUE="$2"
    case "${VALUE}" in
        ''|-*|*[!a-zA-Z0-9._:-]*)
            echo "error: ${VAR_NAME} must be a host name or an IP address, got: '${VALUE}'" >&2
            echo "  allowed: letters, digits, '.', '-', '_', ':' ('-' not first)" >&2
            exit 1
            ;;
    esac
}

# Validate that a value is an IP address: digits, hex letters, '.' and ':'
# Usage: validate_ip "TUMULT_DNS_REDIRECT" "$REDIRECT_IP"
validate_ip() {
    VAR_NAME="$1"
    VALUE="$2"
    case "${VALUE}" in
        ''|*[!0-9a-fA-F.:]*)
            echo "error: ${VAR_NAME} must be an IP address, got: '${VALUE}'" >&2
            echo "  allowed: digits, hex letters, '.', ':'" >&2
            exit 1
            ;;
    esac
}

# Validate that a value is a container name or ID: letters, digits, '_', '.'
# and '-', and no '-' first, so that docker never reads it as an option
# Usage: validate_container "TUMULT_TARGET" "$TARGET"
validate_container() {
    VAR_NAME="$1"
    VALUE="$2"
    case "${VALUE}" in
        ''|-*|*[!a-zA-Z0-9_.-]*)
            echo "error: ${VAR_NAME} must be a container name or ID, got: '${VALUE}'" >&2
            echo "  allowed: letters, digits, '_', '.', '-' ('-' not first)" >&2
            exit 1
            ;;
    esac
}

# Validate that a value names containers for Pumba: a name or an ID as
# validate_container takes it, or a pattern such as re2:^web-[0-9]+$ made of
# letters, digits and the signs of a pattern. No quote, backslash, space or
# line end, and no '-' first, so that Pumba never reads it as an option
# Usage: validate_container_pattern "TUMULT_CONTAINER" "$CONTAINER"
validate_container_pattern() {
    VAR_NAME="$1"
    VALUE="$2"
    case "${VALUE}" in
        re2:?*)
            case "${VALUE#re2:}" in
                *[!a-zA-Z0-9_.^\$*+?\(\)\|{},:\[\]-]*)
                    echo "error: ${VAR_NAME} must be a container name, an ID or a pattern re2:..., got: '${VALUE}'" >&2
                    exit 1
                    ;;
            esac
            ;;
        *) validate_container "${VAR_NAME}" "${VALUE}" ;;
    esac
}

# Validate that a value is a duration such as 30s, 5m, 1h30m or 100ms:
# digits, '.' and the unit letters n, u, m, s and h
# Usage: validate_duration "TUMULT_DURATION" "$DURATION"
validate_duration() {
    VAR_NAME="$1"
    VALUE="$2"
    case "${VALUE}" in
        ''|*[!0-9.nsumh]*)
            echo "error: ${VAR_NAME} must be a duration such as 30s, 5m or 1h30m, got: '${VALUE}'" >&2
            exit 1
            ;;
    esac
}

# Validate that a value is a network interface name: letters, digits, '_',
# '.', ':' and '-', and no '-' first
# Usage: validate_interface "TUMULT_INTERFACE" "$INTERFACE"
validate_interface() {
    VAR_NAME="$1"
    VALUE="$2"
    case "${VALUE}" in
        ''|-*|*[!a-zA-Z0-9_.:-]*)
            echo "error: ${VAR_NAME} must be a network interface name, got: '${VALUE}'" >&2
            echo "  allowed: letters, digits, '_', '.', ':', '-' ('-' not first)" >&2
            exit 1
            ;;
    esac
}

# Validate that a value names processes for pgrep or pkill: letters, digits,
# spaces and '_', '.', '/', ':', '=', '@', '-', no '-' first, and three
# letters or digits in a row. So it reads as no option, and holds no pattern
# that can match every process, such as '.', '.*', '^' or 'a|'
# Usage: validate_process_name "TUMULT_NAME" "$NAME"
validate_process_name() {
    VAR_NAME="$1"
    VALUE="$2"
    case "${VALUE}" in
        ''|-*|*[!a-zA-Z0-9\ _./:=@-]*)
            echo "error: ${VAR_NAME} must name processes with letters, digits, spaces and '_', '.', '/', ':', '=', '@', '-' ('-' not first), got: '${VALUE}'" >&2
            exit 1
            ;;
    esac
    case "${VALUE}" in
        *[a-zA-Z0-9][a-zA-Z0-9][a-zA-Z0-9]*) ;;
        *)
            echo "error: ${VAR_NAME} must hold three letters or digits in a row, so that it can not match every process, got: '${VALUE}'" >&2
            exit 1
            ;;
    esac
}

# Validate that a process pattern holds at least 6 characters other than
# '.': pgrep -f matches it against the whole command line of each process,
# and a '.' there stands for any character.
# Usage: validate_pattern_length "TUMULT_PATTERN" "$PATTERN"
validate_pattern_length() {
    LITERAL="$2"
    while :; do
        case "${LITERAL}" in
            *.*) LITERAL="${LITERAL%%.*}${LITERAL#*.}" ;;
            *) break ;;
        esac
    done
    if [ "${#LITERAL}" -lt 6 ]; then
        echo "error: $1 must hold at least 6 characters other than '.', got: '$2'" >&2
        exit 1
    fi
}

# Validate that a count of processes is a whole number from 1 to 16.
# Usage: validate_process_count "TUMULT_COUNT" "$COUNT"
validate_process_count() {
    validate_integer "$1" "$2"
    case "$2" in
        0*|?[0-9][0-9]*|[2-9][0-9]|1[7-9])
            echo "error: $1 must be from 1 to 16, got: '$2'" >&2
            exit 1
            ;;
    esac
}

# Print a process name as a pattern that pgrep -x matches only to that
# whole name: each '.' stands for itself.
# Usage: literal_process_name "$NAME"
literal_process_name() {
    REST="$1"
    OUT=""
    while [ -n "${REST}" ]; do
        case "${REST}" in
            .*) OUT="${OUT}\\."; REST="${REST#.}" ;;
            *.*) OUT="${OUT}${REST%%.*}"; REST=".${REST#*.}" ;;
            *) OUT="${OUT}${REST}"; REST="" ;;
        esac
    done
    printf '%s' "${OUT}"
}
