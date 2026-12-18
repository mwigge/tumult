#!/usr/bin/env bash
# Runs the official conformance suite of the MCP standard against tumult-mcp
# over HTTP, once for each revision the server is held to. The failures the
# suite may show are in expected-failures-<revision>.yaml, each with its
# reason. Any other failure ends the run with an error, and so does an entry
# that no longer fails.
#
#   cd scripts/mcp-conformance
#   npm ci --ignore-scripts
#   TUMULT_MCP_BIN=../../target/debug/tumult-mcp bash run.sh
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
binary="$(realpath "${TUMULT_MCP_BIN:?set it to the tumult-mcp to check}")"
port="${MCP_CONFORMANCE_PORT:-39417}"
work="$(mktemp -d)"
server=""

clean_up() {
    [ -z "$server" ] || kill "$server" 2>/dev/null || true
    rm -rf "$work"
}
trap clean_up EXIT

# The server of this run only: a home, a lake and a workspace of its own, no
# setting of the caller, and no limit on the requests of the suite.
mkdir "$work/home" "$work/workspace"
cd "$work/workspace"
env -i PATH="$PATH" HOME="$work/home" TUMULT_LAKE_PATH="$work/lake.duckdb" \
    TUMULT_MCP_RATE_LIMIT_RPS=0 \
    "$binary" --transport http --port "$port" --health-port "$((port + 1))" &
server=$!

ready=""
for _ in $(seq 100); do
    kill -0 "$server" 2>/dev/null || break
    if curl -fs "http://127.0.0.1:$((port + 1))/health" >/dev/null; then
        ready=1
        break
    fi
    sleep 0.1
done
if [ -z "$ready" ]; then
    echo "tumult-mcp did not start on port $port" >&2
    exit 1
fi

failed=0
for revision in 2025-11-25 2026-07-28; do
    echo "== MCP conformance, revision $revision"
    "$here/node_modules/.bin/conformance" server \
        --url "http://127.0.0.1:$port/mcp" \
        --requirements "$revision" \
        --expected-failures "$here/expected-failures-$revision.yaml" \
        --output-dir "$work/results" || failed=1
done
exit "$failed"
