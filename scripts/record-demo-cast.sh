#!/usr/bin/env bash
# Record docs/demo/tumult-demo.cast from a real showcase run against the
# live demo stack, with the CLI in the stack, as scripts/demo-topology.sh.
set -euo pipefail
cd "$(dirname "$0")/.."

export TUMULT_BIN="$PWD/scripts/tumult-in-demo.sh"
export TUMULT_LAKE_PATH="$PWD/demo/proof/topology/cast-store.duckdb"
rm -f "$TUMULT_LAKE_PATH"
python3 scripts/record-demo-cast.py docs/demo/tumult-demo.cast
