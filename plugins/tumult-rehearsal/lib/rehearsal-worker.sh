#!/bin/sh
# The stand-in worker of a rehearsal: the one program the plugin starts in
# the background. See rehearsal_beat in beat.sh.
#
# Usage: sh rehearsal-worker.sh AREA_DIR BEAT_MS LIFE_S
set -eu

. "$(dirname "$0")/beat.sh"

rehearsal_beat "$1" "$2" "$3"
