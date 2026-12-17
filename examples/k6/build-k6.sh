#!/bin/sh
# Build a k6 with the PostgreSQL module that pg-load.js imports.
#
#   sh examples/k6/build-k6.sh "$HOME/k6-sql"
#   export TUMULT_K6_BINARY="$HOME/k6-sql"
#
# The module needs k6 2.3 or newer, and the build Go 1.26 or newer. Tumult
# does not let k6 fetch such a binary.
set -eu

OUTPUT="${1:?usage: build-k6.sh <output file>}"

go run go.k6.io/xk6@v1.5.1 build v2.4.0 \
    --with github.com/grafana/xk6-sql@v1.2.4 \
    --with github.com/grafana/xk6-sql-driver-postgres@v0.3.3 \
    --output "${OUTPUT}"
