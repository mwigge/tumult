#!/usr/bin/env bash
# External peers live proof: a fresh daemon on a temp lake takes client
# spans over OTLP/HTTP, the way a service's SDK exports a call to a
# database it does not trace, and the Star Map shows the peer. No docker
# and no mocks. Exit non-zero on any failed expectation. Run it three times
# in a row before a release.
#
#   (cd web && npm ci && npm run build) && cargo build -p tumultd
#   bash scripts/proof/ext-peers/proof.sh [run-number]
#
# The daemon listens on two ports that are free when the proof starts, and
# every post is preceded by a check that the listener on the HTTP port is
# the daemon this script started. Work files land under $PROOF_WORK/run-<n>
# (default: a new temp dir).
set -euo pipefail
S="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$S/../../.." && pwd)"
BIN=${TUMULT_BIN_DIR:-$REPO/target/debug}
OTLP=$REPO/scripts/proof/dora-score/otlp.py

pass() { echo "  ok   $1"; }
fail() { echo "  FAIL $1"; exit 1; }

RUN=${1:-1}
[[ "$RUN" =~ ^[0-9]{1,6}$ ]] || fail "run number must be digits, got '$RUN'"
if [[ -n "${PROOF_WORK:-}" ]]; then
    mkdir -p -- "$PROOF_WORK"
    ROOT=$(cd -- "$PROOF_WORK" && pwd -P)
else
    ROOT=$(mktemp -d -t ext-peers-proof.XXXXXX)
    ROOT=$(cd -- "$ROOT" && pwd -P)
fi
case "$ROOT" in
    /|"$HOME"|"$REPO"|"$REPO"/*) fail "refusing to work under '$ROOT'" ;;
    /*) ;;
    *) fail "the work root must be an absolute path, got '$ROOT'" ;;
esac
WORK=$ROOT/run-$RUN
[[ ! -L "$WORK" ]] || fail "'$WORK' is a symbolic link"
rm -rf -- "$WORK"
mkdir -p -- "$WORK"

[[ -x "$BIN/tumultd" ]] || fail "no tumultd in $BIN (cargo build -p tumultd)"
command -v ss >/dev/null || fail "ss (iproute2) is needed to check who listens on the proof port"

read -r GRPC_PORT HTTP_PORT < <(python3 -c '
import socket
socks = [socket.socket() for _ in range(2)]
for s in socks: s.bind(("127.0.0.1", 0))
print(*[s.getsockname()[1] for s in socks])')
[[ "$GRPC_PORT" =~ ^[0-9]+$ && "$HTTP_PORT" =~ ^[0-9]+$ ]] || fail "could not find two free ports"

export TUMULT_LAKE_PATH=$WORK/lake.duckdb
export KRONIKA_OTLP_GRPC_ADDR=127.0.0.1:$GRPC_PORT
export KRONIKA_OTLP_HTTP_ADDR=127.0.0.1:$HTTP_PORT
export KRONIKA_METRICS_DIR=$REPO/metrics
URL=http://127.0.0.1:$HTTP_PORT

py() { python3 -c "import json,sys; d=json.load(sys.stdin); $1"; }

DPID=
own_daemon() {
    [[ -n "$DPID" ]] || fail "no daemon started"
    kill -0 "$DPID" 2>/dev/null || { tail -20 "$WORK/tumultd.log"; fail "the proof daemon (pid $DPID) is not running"; }
    local listeners
    listeners=$(ss -H -ltnp "sport = :$HTTP_PORT")
    [[ -n "$listeners" ]] || fail "nothing listens on port $HTTP_PORT"
    if grep -v "pid=$DPID," <<<"$listeners" | grep -q .; then
        fail "port $HTTP_PORT is held by another process: $listeners"
    fi
}
stop_daemon() {
    [[ -n "$DPID" ]] || return 0
    kill "$DPID" 2>/dev/null || true
    wait "$DPID" 2>/dev/null || true
    DPID=
}
trap stop_daemon EXIT

# One OTLP request of spans of one service, posted to the proof daemon.
send() { # <service> <otlp.py arguments>
    local service=$1
    shift
    own_daemon
    python3 "$OTLP" --service "$service" --resource deployment.environment.name=proof "$@" |
        curl -fsS --data-binary @- -H 'content-type: application/x-protobuf' "$URL/v1/traces" >/dev/null
}

echo "[1] start tumultd on a fresh lake"
if [[ -n "$(ss -H -ltn "sport = :$HTTP_PORT")" || -n "$(ss -H -ltn "sport = :$GRPC_PORT")" ]]; then
    fail "port $HTTP_PORT or $GRPC_PORT was taken before the daemon started"
fi
RUST_LOG=warn "$BIN/tumultd" serve >"$WORK/tumultd.log" 2>&1 &
DPID=$!
for _ in $(seq 1 60); do
    kill -0 "$DPID" 2>/dev/null || { cat "$WORK/tumultd.log"; fail "the daemon exited at start"; }
    curl -fs "$URL/healthz" >/dev/null 2>&1 && break
    sleep 0.5
done
curl -fs "$URL/healthz" >/dev/null || { cat "$WORK/tumultd.log"; fail "daemon did not come up"; }
own_daemon
pass "daemon healthy on port $HTTP_PORT"

echo "[2] post client spans that no span answers"
# checkout calls the database twice and ledger three times, on as many
# days; the address carries a port and capitals.
send checkout --kind client --name "SELECT orders" --count 2 \
    --attr db.system.name=postgresql --attr server.address=Payments-DB:5432
send ledger --kind client --name "SELECT entries" --count 3 \
    --attr db.system.name=postgresql --attr server.address=payments-db
send checkout --kind client --name "POST /charge" --attr server.service.name=card-gateway
# A technology alone names nothing, and the runner's own probes name no peer.
send checkout --kind client --name "SELECT 1" --attr db.system.name=mysql
send tumult --kind client --name clickhouse.connect --attr server.address=clickhouse
pass "five OTLP requests accepted"

echo "[3] the Star Map shows each peer once, under its busiest caller"
expect='
nodes = {n["id"]: n for n in d["nodes"]}
edges = {e["id"]: e for e in d["edges"]}
ext = sorted(i for i in nodes if i.startswith("ext:"))
assert ext == ["ext:card-gateway", "ext:payments-db"], ext
db = nodes["ext:payments-db"]
assert (db["kind"], db["label"], db["env"]) == ("ext", "payments-db", "proof"), db
assert db["technology"] == "postgresql", db
assert db["parent"] == "svc:ledger", db
assert nodes["ext:card-gateway"]["technology"] is None
assert nodes["ext:card-gateway"]["parent"] == "svc:checkout"
for caller, calls in [("checkout", 2), ("ledger", 3)]:
    e = edges["svc:%s|calls|ext:payments-db" % caller]
    assert (e["source"], e["weight"], e["errors"]) == ("observed", calls, 0), e
assert "mysql" not in json.dumps(d) and "clickhouse" not in json.dumps(d)
'
ok=
for _ in $(seq 1 60); do
    curl -fs -H 'Cache-Control: no-cache' "$URL/api/starmap?range=7d" >"$WORK/starmap.json"
    if py "$expect" <"$WORK/starmap.json" 2>"$WORK/check.err"; then
        ok=1
        break
    fi
    sleep 0.5
done
[[ -n "$ok" ]] || { cat "$WORK/check.err"; fail "the Star Map never showed the peers as expected"; }
pass "ext:payments-db (postgresql, env proof) under svc:ledger, calls 2 and 3 observed; ext:card-gateway under svc:checkout"
pass "no node from a technology alone or from the runner"

echo "[4] the kinds filter keeps the peers"
curl -fs "$URL/api/starmap?range=7d&kinds=ext,service" >"$WORK/kinds.json"
py 'kinds = {n["kind"] for n in d["nodes"]}; assert kinds == {"ext", "service"}, kinds; assert any(n["id"] == "ext:payments-db" for n in d["nodes"])' <"$WORK/kinds.json"
pass "kinds=ext,service keeps both peers"

echo "ALL EXT-PEERS PROOF CHECKS PASSED (run $RUN)"
