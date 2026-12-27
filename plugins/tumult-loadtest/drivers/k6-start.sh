#!/bin/sh
# Start a k6 load test as a background process
#
# Environment variables:
#   TUMULT_K6_SCRIPT    - Path to k6 test script (required)
#   TUMULT_K6_VUS       - Number of virtual users (default: 10)
#   TUMULT_K6_DURATION  - Test duration (default: 30s)
#   TUMULT_K6_OUT       - Output format (default: json=k6-results.json in the
#                         folder of the run)
#   TUMULT_OTEL_ENDPOINT - If set, k6 sends its metrics there over OTLP gRPC,
#                          as Tumult sends its own (such as
#                          http://collector:4317; a path is not used)
# Tumult gives the files that an argument names as paths in its folder for
# files (TUMULT_FILES_DIR). The k6 it starts is the k6 of its PATH, in a
# session of its own that ends with the run, and the PID file k6.pid and
# the start of its output, k6.log, are in the folder that Tumult gives each
# run.
set -eu

. "$(dirname "$0")/../../lib/validate.sh"

SCRIPT="${TUMULT_K6_SCRIPT:?TUMULT_K6_SCRIPT is required}"
VUS="${TUMULT_K6_VUS:-10}"
DURATION="${TUMULT_K6_DURATION:-30s}"
RUN_DIR="${TUMULT_RUN_DIR:?Tumult gives each run a folder in TUMULT_RUN_DIR}"
PIDFILE="${RUN_DIR}/k6.pid"
# The `:-` default also covers an explicitly empty TUMULT_K6_OUT, so OUT can
# never reach --out empty.
OUT="${TUMULT_K6_OUT:-json=${RUN_DIR}/k6-results.json}"

# VUS is passed to --vus and must be a positive integer.
validate_integer "TUMULT_K6_VUS" "${VUS}"

# Duration must be a k6 duration such as 30s, 5m, 1h30m — digits plus the
# h/m/s unit letters only, so nothing can word-split or inject extra args.
case "${DURATION}" in
    ''|*[!0-9hms]*)
        echo "error: TUMULT_K6_DURATION must be a k6 duration like 30s, 5m, 1h30m, got: '${DURATION}'" >&2
        exit 1
        ;;
esac

if ! command -v k6 >/dev/null 2>&1; then
    echo "error: k6 not found (install from https://k6.io)" >&2
    exit 1
fi

if [ ! -f "${SCRIPT}" ]; then
    echo "error: k6 script not found: ${SCRIPT##*/}" >&2
    exit 1
fi

# Build the k6 argv as discrete quoted words (never an unquoted string,
# which would word-split and allow argument injection).
set -- run --vus "${VUS}" --duration "${DURATION}" --out "${OUT}"

# The output opentelemetry of k6 takes the address of a gRPC collector as
# a host and a port, with no scheme: the port of the scheme when the URL
# names none. Over http it sends with no TLS. A user and a password in the
# URL are left out.
if [ -n "${TUMULT_OTEL_ENDPOINT:-}" ]; then
    SCHEME="${TUMULT_OTEL_ENDPOINT%%://*}"
    ADDRESS="${TUMULT_OTEL_ENDPOINT#*://}"
    ADDRESS="${ADDRESS%%/*}"
    ADDRESS="${ADDRESS##*@}"
    case "${SCHEME}" in
        http) PORT=80 ;;
        https) PORT=443 ;;
        *)
            echo "error: TUMULT_OTEL_ENDPOINT must be an http or https URL" >&2
            exit 1
            ;;
    esac
    case "${ADDRESS}" in
        *\]:*|[!\[]*:*) ;;
        *) ADDRESS="${ADDRESS}:${PORT}" ;;
    esac
    set -- "$@" --out opentelemetry
    # k6 tries for 3 s to send its last metrics, so a collector that does not
    # answer never holds up its end.
    export OTEL_EXPORTER_OTLP_TIMEOUT=3000
    export K6_OTEL_EXPORTER_PROTOCOL=grpc
    export K6_OTEL_GRPC_EXPORTER_ENDPOINT="${ADDRESS}"
    if [ "${SCHEME}" = http ]; then
        export K6_OTEL_GRPC_EXPORTER_INSECURE=true
    fi
fi

# k6 can fetch another k6 binary for the extensions that a script imports.
# It does not do so here: it runs the k6 of its PATH. The second name is the
# one that older versions of k6 read.
export K6_AUTO_EXTENSION_RESOLUTION=false
export K6_BINARY_PROVISIONING=false

K6_PID=""
cleanup() { [ -z "${K6_PID}" ] || kill "${K6_PID}" 2>/dev/null; }
trap cleanup INT TERM

# The name of the script only: a caller of a service learns no folder of
# its host.
echo "starting k6: ${VUS} VUs, ${DURATION}, script=${SCRIPT##*/}"
mkdir -p "${RUN_DIR}/sessions"
rm -f "${PIDFILE}"
# The k6 in a session of its own that the run claims, so the end of the
# run ends it. The session writes the PID file, and the output of the k6 to
# k6.log. It does not hold the output of this step.
setsid sh "$(dirname "$0")/../lib/k6-session.sh" "${RUN_DIR}" "$@" "${SCRIPT}" \
    </dev/null >/dev/null 2>&1 &
I=0
until { read -r K6_PID && read -r MARK && read -r SESSION_ID \
    && [ "${MARK}" = "written by k6-start" ]; } \
    2>/dev/null < "${PIDFILE}"; do
    I=$(( I + 1 ))
    if [ "${I}" -gt 50 ]; then
        echo "error: k6 did not start within 5 s" >&2
        exit 1
    fi
    sleep 0.1
done
echo "k6 started (PID: ${K6_PID})"

# Watch it for 2 seconds: a k6 that can not read its script or its options
# ends within that time, and its error would go with the folder of the run.
STATUS=""
I=0
while [ "${I}" -lt 20 ]; do
    if read -r STATUS 2>/dev/null < "${RUN_DIR}/k6.exit.${SESSION_ID}"; then
        break
    fi
    I=$(( I + 1 ))
    sleep 0.1
done
# A process that k6 left can hold its output: its status is there then.
if [ -z "${STATUS}" ]; then
    read -r STATUS 2>/dev/null < "${RUN_DIR}/k6.status.${SESSION_ID}" || STATUS=0
fi
if [ "${STATUS}" -ne 0 ]; then
    echo "error: k6 ended with the exit code ${STATUS} within 2 s of its start. Its last lines:" >&2
    # A path in them becomes the name of its file: a caller of a service
    # learns no folder of its host. The address of a URL stays.
    tail -c 4000 "${RUN_DIR}/k6.log" | tail -n 10 \
        | sed -e 's|file://||g' -e 's|^| |' \
            -e "s|\([^:/A-Za-z0-9._-]\)/[^] \"'(),]*/|\1|g" -e 's|^ ||' >&2
    exit 1
fi
