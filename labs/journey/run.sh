#!/bin/sh
# The first-time journey of the learn labs, walked in a browser. make
# lab-check runs it last, with the stack it started in LAB_SHELL_URL,
# KRONIKA_URL and LAB_ENV_FILE. labs/journey/walk.py says what it walks.
#
#   sh labs/journey/run.sh [--list] [--theme light|dark] [--width 1440|390]
#                          [--shots DIR] [--timeout SECONDS]
#
# --list prints the steps and needs no browser. The pictures of the steps
# go to labs/journey/shots unless --shots names a folder.
#
# LAB_BROWSER_PYTHON is a Python with playwright and its Chromium (python3
# by default), as for the browser proofs of the labs; set
# PLAYWRIGHT_CHROMIUM_EXECUTABLE to start another Chromium.
#
# Exit 0 when every step passes, 1 when a step fails (the last line names
# the theme, the width and the step), and 2 for a wrong argument or a stack
# the walk cannot use.

set -eu

here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
python=${LAB_BROWSER_PYTHON:-python3}
if ! command -v "$python" >/dev/null 2>&1; then
    echo "The journey needs a Python with playwright: LAB_BROWSER_PYTHON ($python) is not a program." >&2
    exit 2
fi
exec "$python" -B "$here/walk.py" "$@"
