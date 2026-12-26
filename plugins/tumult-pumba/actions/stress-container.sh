#!/bin/sh
# tumult-pumba: CPU/memory/IO stress injection inside container.
#
# Uses Pumba's stress command (backed by stress-ng inside the container).
#
# Environment variables:
#   TUMULT_CONTAINER    — target container name or ID (required)
#   TUMULT_DURATION     — stress duration (default: 30s)
#   TUMULT_STRESS_TYPE  — one of: cpu, memory, io, all (default: cpu)
#   TUMULT_CPU_WORKERS  — number of CPU stress workers (default: 1)
#   TUMULT_MEM_WORKERS  — number of memory stress workers (default: 1)
#   TUMULT_IO_WORKERS   — number of IO stress workers (default: 1)
#   TUMULT_PUMBA_IMAGE  — Pumba image, set by the operator only (default: ghcr.io/alexei-led/pumba:1.6.0, pinned by digest)
#   TUMULT_STRESS_IMAGE - stress-ng image that Pumba starts, set by the operator only (default:
#                         ghcr.io/alexei-led/stress-ng:0.20.01, pinned by digest).
#                         That stress-ng picks code by CPU model, so it can stop
#                         with SIGILL on a VM where AVX-512 cannot run. A
#                         stress-ng built on Alpine does not do that.
#                         Pumba does not pull an image of the operator that
#                         is on this machine already, such as one built here.

set -eu

. "$(dirname "$0")/../../lib/validate.sh"
. "$(dirname "$0")/../../lib/json.sh"
. "$(dirname "$0")/../lib/pumba.sh"
pumba_needs_the_socket

CONTAINER="${TUMULT_CONTAINER:?error: TUMULT_CONTAINER is required}"
DURATION="${TUMULT_DURATION:-30s}"
STRESS_TYPE="${TUMULT_STRESS_TYPE:-cpu}"
CPU_WORKERS="${TUMULT_CPU_WORKERS:-1}"
MEM_WORKERS="${TUMULT_MEM_WORKERS:-1}"
IO_WORKERS="${TUMULT_IO_WORKERS:-1}"
PUMBA_IMAGE="${TUMULT_PUMBA_IMAGE:-ghcr.io/alexei-led/pumba:1.6.0@sha256:11ed15538c7ec688628e2f53917d949e8c16418c146742731c3030ef276b6057}"
STRESS_IMAGE="${TUMULT_STRESS_IMAGE:-ghcr.io/alexei-led/stress-ng:0.20.01@sha256:6f5de54261666970ce98abb2d710b6337c44575cd31c5886c63745323a7c12a2}"

validate_container_pattern "TUMULT_CONTAINER" "${CONTAINER}"
validate_enum "TUMULT_STRESS_TYPE" "$STRESS_TYPE" "cpu memory io all"
validate_integer "TUMULT_CPU_WORKERS" "$CPU_WORKERS"
# The stressors below are one argument with words for stress-ng, so each
# value in them must be one word of its form.
validate_integer "TUMULT_MEM_WORKERS" "$MEM_WORKERS"
validate_integer "TUMULT_IO_WORKERS" "$IO_WORKERS"
validate_duration "TUMULT_DURATION" "$DURATION"

STRESSORS=""
case "$STRESS_TYPE" in
    cpu)  STRESSORS="--cpu ${CPU_WORKERS} --timeout ${DURATION}" ;;
    memory) STRESSORS="--vm ${MEM_WORKERS} --vm-bytes 64M --timeout ${DURATION}" ;;
    io) STRESSORS="--io ${IO_WORKERS} --timeout ${DURATION}" ;;
    all) STRESSORS="--cpu ${CPU_WORKERS} --vm ${MEM_WORKERS} --io ${IO_WORKERS} --timeout ${DURATION}" ;;
esac

# The pumba argv as discrete quoted words: the stressors are one argument.
set -- stress --duration "${DURATION}" --stress-image "${STRESS_IMAGE}" "--stressors=${STRESSORS}"
if [ -n "${TUMULT_STRESS_IMAGE:-}" ] && command -v docker >/dev/null 2>&1 \
    && docker image inspect "${STRESS_IMAGE}" >/dev/null 2>&1; then
    set -- "$@" --pull-image=false
fi

# The error output of Pumba is kept for the journal; its output is not.
PUMBA_STATUS=0
if command -v pumba >/dev/null 2>&1; then
    PUMBA_ERRORS=$(pumba "$@" "${CONTAINER}" 2>&1 >/dev/null) || PUMBA_STATUS=$?
else
    DOCKER_SOCK="${DOCKER_HOST:-unix:///var/run/docker.sock}"
    SOCK_PATH="$(echo "$DOCKER_SOCK" | sed 's|unix://||')"
    PUMBA_ERRORS=$(docker run --rm -v "${SOCK_PATH}:${SOCK_PATH}" -e "DOCKER_HOST=${DOCKER_SOCK}" \
        "${PUMBA_IMAGE}" "$@" "${CONTAINER}" 2>&1 >/dev/null) || PUMBA_STATUS=$?
fi
pumba_result "${PUMBA_STATUS}" "${PUMBA_ERRORS}"

cat <<EOF
{"chaos.tool":"pumba","chaos.type":"stress","chaos.action":$(json_text "${STRESS_TYPE}"),"chaos.container":$(json_text "${CONTAINER}"),"chaos.duration":$(json_text "${DURATION}"),"stress.cpu_workers":${CPU_WORKERS},"stress.mem_workers":${MEM_WORKERS},"stress.io_workers":${IO_WORKERS},"traceparent":$(json_text "${TRACEPARENT:-}")}
EOF
