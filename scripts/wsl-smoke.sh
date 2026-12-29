#!/bin/sh
# Does Tumult work in WSL 2? .github/workflows/wsl.yml runs this inside a
# distribution on a Windows machine, in a folder with the programs, the
# examples and the scripts of the build.
#
# Usage: wsl-smoke.sh runs     - the first experiment, and the daemon ready
#        wsl-smoke.sh serve    - a daemon on 127.0.0.1:4318, until it is ended
#        wsl-smoke.sh network  - a delay of the loopback interface with tc
set -eu

HERE="$(cd "$(dirname "$0")/.." && pwd)"
PATH="$HERE:$PATH"
export PATH

case "$(uname -r)" in
    *microsoft*WSL2*) ;;
    *)
        echo "error: this is not WSL 2: its kernel is $(uname -r)" >&2
        exit 1
        ;;
esac

# Everything a run writes goes to a folder of this script.
HOME="$(mktemp -d)"
export HOME
trap 'rm -rf "$HOME"' EXIT

case "${1:-}" in
    runs)
        echo "The first process is $(cat /proc/1/comm)."
        tumult --version
        cd "$HOME"
        tumult init
        tumult run experiment.toon
        python3 "$HERE/scripts/smoke-daemon-binary.py" "$HERE/tumultd" --metrics-dir "$HERE/metrics"
        ;;
    serve)
        # The one-time password is of no use to anyone: the server ends with
        # the job.
        tumultd create-admin >/dev/null
        TUMULT_ENVIRONMENT=dev tumultd
        ;;
    network)
        cd "$HOME"
        tumult run "$HERE/examples/network-latency.toon"
        # The delay of 100 ms is on the way there and on the way back.
        ms="$(sed -n 's/^ *verify-under-latency,probe,succeeded,[^"]*"\([0-9.]*\)",.*/\1/p' journal.toon)"
        echo "A ping under the delay took ${ms:-an unknown number of} ms."
        awk -v ms="${ms:-0}" 'BEGIN { exit !(ms >= 200) }'
        ;;
    *)
        echo "usage: wsl-smoke.sh runs|serve|network" >&2
        exit 2
        ;;
esac
