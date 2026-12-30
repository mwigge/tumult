#!/bin/sh
# Tumult — composable stack launcher
#
# Start one or more bundles:
#   ./start.sh                  # infra + observe (default)
#   ./start.sh infra            # chaos targets only
#   ./start.sh infra observe    # targets + observability
#   ./start.sh tumult           # MCP server (needs infra and a tumultd)
#   ./start.sh all              # everything; skips aqe without ../agentic-qe,
#                               # and the MCP server without a tumultd
#   ./start.sh status           # list the containers
#   ./start.sh down             # stop all, keep the data
#
# Bundles:
#   infra   — PostgreSQL, Redis, Kafka, SSH (chaos targets)
#   observe — SigNoz standalone + OTel Collector
#   tumult  — Tumult MCP server (containerized); needs TUMULT_MCP_DAEMON_URL
#   aqe     — Agentic QE Fleet (requires ../agentic-qe clone)

set -eu

COMPOSE_DIR="$(cd "$(dirname "$0")/docker" && pwd)"
PROJECT_DIR="$(cd "$(dirname "$0")" && pwd)"

# Detect compose command (v2 plugin or standalone)
if docker compose version >/dev/null 2>&1; then
    COMPOSE="docker compose"
else
    COMPOSE="docker-compose"
fi

INFRA="${COMPOSE} -f ${COMPOSE_DIR}/docker-compose.yml"
OBSERVE="${COMPOSE} -f ${COMPOSE_DIR}/docker-compose.observability.yml"
AQE="${COMPOSE} -f ${COMPOSE_DIR}/docker-compose.aqe.yml"
TUMULT="${COMPOSE} -f ${COMPOSE_DIR}/docker-compose.tumult.yml"

# Ensure network exists
docker network create tumult-e2e 2>/dev/null || true

# Whether Compose finds a daemon for the MCP server: in this shell or in an
# .env file. The daemon says who the token of each caller names, and the
# server does not start without one.
has_daemon() {
    ${TUMULT} config 2>/dev/null | grep -Eq 'TUMULT_DAEMON_URL: "?https?:'
}

start_bundle() {
    case "$1" in
        infra)
            echo "Starting chaos targets (PostgreSQL, Redis, Kafka, SSH)..."
            ${INFRA} up -d
            ;;
        observe)
            echo "Starting observability (SigNoz + OTel Collector)..."
            ${OBSERVE} up -d
            ;;
        tumult)
            if ! has_daemon; then
                echo "The MCP server needs a tumultd, which says who the token of each caller names."
                echo "Name yours, then start again:"
                echo "  TUMULT_MCP_DAEMON_URL=https://tumultd.example.org:4318 ./start.sh tumult"
                echo "See \"Tokens for agents\" in docs/guides/mcp-guide.md. The demo has a tumultd: make demo"
                exit 1
            fi
            echo "Starting Tumult MCP server..."
            ${TUMULT} up -d
            ;;
        aqe)
            if [ ! -d "${PROJECT_DIR}/../agentic-qe" ]; then
                echo "Agentic QE not found. Clone it first:"
                echo "  git clone https://github.com/proffesor-for-testing/agentic-qe.git ../agentic-qe"
                return 1 2>/dev/null || exit 1
            fi
            echo "Starting Agentic QE Fleet..."
            ${AQE} up -d
            ;;
        *)
            echo "There is no bundle '$1'."
            echo "The bundles: infra, observe, tumult, aqe, all, status, down"
            exit 1
            ;;
    esac
}

if [ $# -eq 0 ]; then
    # Default: infra + observe
    start_bundle infra
    start_bundle observe
    echo ""
    echo "Stack ready:"
    echo "  Chaos targets:  PG :15432  Redis :16379  Kafka :19092  SSH :12222"
    echo "  SigNoz UI:      http://localhost:3301  (admin@tumult.local, Tumult-local-1)"
    echo "  OTLP endpoint:  http://localhost:14317"
elif [ "$1" = "all" ]; then
    start_bundle infra
    start_bundle observe
    MCP=""
    if has_daemon; then
        start_bundle tumult
        MCP="http://localhost:3100"
    else
        echo "Skipping the MCP server: TUMULT_MCP_DAEMON_URL names no tumultd."
    fi
    if [ -z "${MCP}" ]; then
        echo "Skipping Agentic QE: it calls the MCP server."
    elif [ -d "${PROJECT_DIR}/../agentic-qe" ]; then
        start_bundle aqe
    else
        echo "Skipping Agentic QE: no clone in ../agentic-qe."
    fi
    echo ""
    echo "Full stack ready:"
    echo "  Chaos targets:  PG :15432  Redis :16379  Kafka :19092  SSH :12222"
    echo "  SigNoz UI:      http://localhost:3301  (admin@tumult.local, Tumult-local-1)"
    echo "  OTLP endpoint:  http://localhost:14317"
    [ -z "${MCP}" ] || echo "  Tumult MCP:     ${MCP}"
elif [ "$1" = "down" ]; then
    echo "Stopping all bundles..."
    ${TUMULT} down 2>/dev/null || true
    ${OBSERVE} down 2>/dev/null || true
    ${INFRA} down 2>/dev/null || true
    docker network rm tumult-e2e 2>/dev/null || true
    echo "All stopped."
elif [ "$1" = "status" ]; then
    docker ps --format "table {{.Names}}\t{{.Status}}\t{{.Ports}}" 2>/dev/null | grep -E "tumult|signoz|postgres|redis|kafka|sshd|otel|aqe" || echo "No containers running."
else
    for bundle in "$@"; do
        start_bundle "$bundle"
    done
fi
