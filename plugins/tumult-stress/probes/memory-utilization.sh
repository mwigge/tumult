#!/bin/sh
# Probe: current memory utilization percentage
# Outputs a single float value (0-100)
set -eu

OS="$(uname -s)"
case "${OS}" in
    Linux)
        awk '/MemTotal/ {total=$2} /MemAvailable/ {avail=$2} END { printf "%.1f", (1 - avail/total) * 100 }' /proc/meminfo
        ;;
    *)
        echo "error: unsupported OS: ${OS}" >&2
        exit 1
        ;;
esac
