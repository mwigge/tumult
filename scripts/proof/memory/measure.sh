#!/usr/bin/env bash
# Measure the memory each service of the demo stack really uses (round
# 3.1.1, O6), for the column "Measured use" of the README table "What the
# install starts".
#
# Run it after a settled `make demo`: the stack up, the fault sweep of the
# start done, and a few minutes of quiet. It reads `docker stats` of every
# running container of the compose project tumult-demo MEMORY_SAMPLES times,
# MEMORY_INTERVAL seconds apart (6 and 10 by default), and keeps the highest
# use of each service. It writes memory.tsv to PROOF_WORK (default: a new
# temp dir) and prints the use of each service and in all.
#
#   bash scripts/proof/memory/measure.sh            measure and print
#   bash scripts/proof/memory/measure.sh --readme   also write the column of the README
#
# It reads Docker only: it starts and stops nothing. Measure with the
# default settings of the stack (SigNoz on), as the README table lists it.
# Exit 0 when it measured, 2 when no container of the stack is there.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
for tool in docker python3; do
    command -v "$tool" >/dev/null 2>&1 || { echo "this measure needs $tool" >&2; exit 2; }
done
exec python3 -B "$here/measure.py" "$@"
