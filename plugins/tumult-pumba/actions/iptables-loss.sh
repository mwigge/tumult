#!/bin/sh
# tumult-pumba: Drop incoming packets to container via iptables.
#
# Unlike netem (which affects egress), iptables loss affects ingress.
#
# Environment variables:
#   TUMULT_CONTAINER   — target container name or ID (required)
#   TUMULT_LOSS_PCT    — drop probability percentage 0-100 (default: 10)
#   TUMULT_DURATION    — chaos duration (default: 30s)
#   TUMULT_PUMBA_IMAGE — Pumba image, set by the operator only (default: ghcr.io/alexei-led/pumba:1.6.0, pinned by digest)

set -eu

. "$(dirname "$0")/../../lib/validate.sh"
. "$(dirname "$0")/../../lib/json.sh"

CONTAINER="${TUMULT_CONTAINER:?error: TUMULT_CONTAINER is required}"
LOSS_PCT="${TUMULT_LOSS_PCT:-10}"
DURATION="${TUMULT_DURATION:-30s}"
PUMBA_IMAGE="${TUMULT_PUMBA_IMAGE:-ghcr.io/alexei-led/pumba:1.6.0@sha256:11ed15538c7ec688628e2f53917d949e8c16418c146742731c3030ef276b6057}"

validate_container_pattern "TUMULT_CONTAINER" "${CONTAINER}"
validate_number "TUMULT_LOSS_PCT" "$LOSS_PCT"
validate_duration "TUMULT_DURATION" "$DURATION"

# The pumba argv as discrete quoted words, never one string that splits.
set -- iptables -d "${DURATION}" loss --probability "${LOSS_PCT}"

if command -v pumba >/dev/null 2>&1; then
    pumba "$@" "${CONTAINER}" >/dev/null 2>&1
else
    DOCKER_SOCK="${DOCKER_HOST:-unix:///var/run/docker.sock}"
    SOCK_PATH="$(echo "$DOCKER_SOCK" | sed 's|unix://||')"
    docker run --rm -v "${SOCK_PATH}:${SOCK_PATH}" -e "DOCKER_HOST=${DOCKER_SOCK}" \
        "${PUMBA_IMAGE}" "$@" "${CONTAINER}" >/dev/null 2>&1
fi

cat <<EOF
{"chaos.tool":"pumba","chaos.type":"iptables","chaos.action":"loss","chaos.container":$(json_text "${CONTAINER}"),"chaos.duration":$(json_text "${DURATION}"),"iptables.loss_pct":${LOSS_PCT},"traceparent":$(json_text "${TRACEPARENT:-}")}
EOF
