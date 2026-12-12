#!/usr/bin/env bash
# Live proof of the downstream mode of the perf lab shop (round 3.1.1, R3).
#
# It builds the shop image, starts the shop with a stub downstream as the
# compose project r311-shop, and runs check.py. Build 1.0.0 waits for a slow
# downstream and answers 503 when it fails. Build 1.4.0 answers the fallback
# after its 300 ms timeout, also for 16 checkouts at once, and 200 ok when the
# downstream is fine again. A fault lease still ends on its own.
#
#   bash scripts/proof/shop-downstream/proof.sh [run-number]
#
# Needs docker with compose v2, and python3. Two free loopback ports are
# picked from 8095 up. PROOF_PROJECT names another compose project. Evidence
# lands in PROOF_WORK (default: a new temp dir): the check output, each
# answer of the shop as a JSON line, and the compose logs. At the end the
# stack is removed with its volumes and the image it built. No other compose
# project is touched. Exit 0 on PASS, 1 when a check fails, 2 when a tool is
# missing or the stack does not start.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
run="${1:-1}"
project="${PROOF_PROJECT:-r311-shop}"
compose=(docker compose -p "$project" -f "$here/compose.yml")

for tool in docker python3; do
    command -v "$tool" >/dev/null 2>&1 || { echo "this proof needs $tool"; exit 2; }
done

work="${PROOF_WORK:-$(mktemp -d)}"
mkdir -p "$work"

# The first port from $1 up that nothing on 127.0.0.1 holds.
free_port() {
    python3 - "$1" <<'PY'
import socket
import sys

for port in range(int(sys.argv[1]), 8200):
    with socket.socket() as probe:
        try:
            probe.bind(("127.0.0.1", port))
        except OSError:
            continue
    print(port)
    break
else:
    sys.exit(f"no free port from {sys.argv[1]} to 8199")
PY
}

SHOP_PORT="$(free_port 8095)"
STUB_PORT="$(free_port "$((SHOP_PORT + 1))")"
SHOP_TOKEN="$(python3 -c 'import secrets; print(secrets.token_hex(16))')"
export SHOP_PORT STUB_PORT SHOP_TOKEN

finish() {
    "${compose[@]}" logs --no-color >"$work/compose-run$run.log" 2>&1 || true
    "${compose[@]}" down -v --rmi local --remove-orphans >/dev/null 2>&1 || true
}
# A stack left by an earlier run of this project goes first.
"${compose[@]}" down -v --remove-orphans >/dev/null 2>&1 || true
trap finish EXIT

echo "run $run: project $project, shop 127.0.0.1:$SHOP_PORT, stub 127.0.0.1:$STUB_PORT"
echo "evidence in $work"
if ! "${compose[@]}" up -d --build --wait --wait-timeout 120; then
    echo "the stack did not start; see $work/compose-run$run.log"
    exit 2
fi

set +e
python3 -B "$here/check.py" \
    --shop "http://127.0.0.1:$SHOP_PORT" \
    --stub "http://127.0.0.1:$STUB_PORT" \
    --token "$SHOP_TOKEN" \
    --out "$work/answers-run$run.jsonl" | tee "$work/check-run$run.log"
status="${PIPESTATUS[0]}"
set -e
exit "$status"
