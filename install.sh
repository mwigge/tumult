#!/bin/sh
# Tumult — one-command setup
#
# Usage:
#   curl -sSL https://raw.githubusercontent.com/mwigge/tumult/main/install.sh | sh
#
# Or locally:
#   ./install.sh
#
# What this does:
#   1. Clones the repo (if not already in it), or updates the clone of an
#      earlier run
#   2. Builds the tumult binary (requires Rust toolchain) and copies it to a
#      folder on your PATH (TUMULT_INSTALL_DIR chooses the folder)
#   3. Starts the Docker infrastructure (requires Docker)
#   4. Extracts the SSH test key
#   5. Runs a sample experiment to verify everything works
#   6. Starts the demo stack: the demo, the web UI Krönika and SigNoz
#      (TUMULT_SKIP_DEMO=1 skips it, and steps 3 and 4, so no container
#      starts and Docker is not needed; so does TUMULT_SKIP_UI=1). A clone at
#      the tag of a release pulls the images of that release; any other
#      clone builds them, and so does TUMULT_BUILD=1
#
# After install, run:
#   tumult init              — scaffold a new experiment.toon from a template
#   tumult run experiment.toon — run an experiment
#   tumult discover          — list available plugins and actions
#   make demo                - start the demo stack again (in the clone)

set -eu

REPO_URL="https://github.com/mwigge/tumult.git"
BINARY_NAME="tumult"

# ── Colors ─────────────────────────────────────────────────────
# Colour is an extra: each kind of line also says what it is in words or
# with a mark, for readers who cannot tell red from green and for output
# with no colour. No colour is written when NO_COLOR is set
# (https://no-color.org) or when the output is not a terminal.
if [ -z "${NO_COLOR:-}" ] && [ -t 1 ]; then
    RED='\033[1;31m'
    GREEN='\033[0;32m'
    YELLOW='\033[0;33m'
    NC='\033[0m'
else
    RED=''
    GREEN=''
    YELLOW=''
    NC=''
fi

info()  { printf "[tumult] %s\n" "$1"; }
ok()    { printf "${GREEN}[tumult] ✓${NC} %s\n" "$1"; }
warn()  { printf "${YELLOW}[tumult] warning:${NC} %s\n" "$1"; }
fail()  { printf "${RED}[tumult] error:${NC} %s\n" "$1"; exit 1; }

# ── Prerequisites ──────────────────────────────────────────────

# TUMULT_SKIP_DEMO=1 installs the CLI alone: no container starts, so Docker
# is not needed. TUMULT_SKIP_UI is the old name.
SKIP_FLAG=""
[ "${TUMULT_SKIP_UI:-0}" != 1 ] || SKIP_FLAG=TUMULT_SKIP_UI
[ "${TUMULT_SKIP_DEMO:-0}" != 1 ] || SKIP_FLAG=TUMULT_SKIP_DEMO

info "Checking prerequisites..."

command -v git >/dev/null 2>&1 || fail "git is required. Install it first."
command -v cargo >/dev/null 2>&1 || fail "Rust toolchain required. Install from https://rustup.rs"
command -v make >/dev/null 2>&1 || fail "make is required. Install your system's build tools."

if [ -n "$SKIP_FLAG" ]; then
    ok "Prerequisites: git, cargo and make are present ($SKIP_FLAG=1 starts no container, so Docker is not needed)"
else
    command -v docker >/dev/null 2>&1 || fail "Docker is required. Install Docker Desktop or Colima."
    # Check Docker is running
    docker info >/dev/null 2>&1 || fail "Docker daemon is not running. Start Docker Desktop or 'colima start'."
    ok "Prerequisites: git, cargo, docker and make are present"
fi

# ── Clone or detect repo ───────────────────────────────────────

if [ -f "Cargo.toml" ] && grep -q "tumult" Cargo.toml 2>/dev/null; then
    info "Already in Tumult repo"
    TUMULT_DIR="$(pwd)"
elif [ -e tumult ]; then
    # A second run from the same folder: update the clone, do not fail on it.
    TUMULT_DIR="$(pwd)/tumult"
    if [ -d tumult/.git ] && grep -q "tumult" tumult/Cargo.toml 2>/dev/null; then
        info "Found a Tumult clone in $TUMULT_DIR; updating it..."
        git -C "$TUMULT_DIR" pull --ff-only \
            || warn "Could not update $TUMULT_DIR (local changes, or no network); installing what is there"
    else
        fail "$TUMULT_DIR exists and is not a Tumult clone. Move it away, or run this from another folder."
    fi
    cd "$TUMULT_DIR"
else
    info "Cloning Tumult..."
    git clone "$REPO_URL" tumult
    TUMULT_DIR="$(pwd)/tumult"
    cd "$TUMULT_DIR"
fi

# ── Build ──────────────────────────────────────────────────────

info "Building tumult (release mode)..."
cargo build --release --locked -p tumult-cli -p tumult-net || fail "Build failed; existing binaries were not installed"

TUMULT_BIN="$TUMULT_DIR/target/release/$BINARY_NAME"
if [ ! -f "$TUMULT_BIN" ]; then
    fail "Build failed — binary not found at $TUMULT_BIN"
fi
ok "Built: $TUMULT_BIN"

# ── Install binary ─────────────────────────────────────────────
#
# Put `tumult` in a folder that is already on the PATH and that this user may
# write, so the command works when this script ends. /usr/local/bin is often
# closed to the user (a managed Mac, or no such folder on Apple silicon), so
# the folders of the user follow. Set TUMULT_INSTALL_DIR to choose the folder.

on_path() {
    case ":$PATH:" in
        *":$1:"*) return 0 ;;
        *) return 1 ;;
    esac
}

INSTALL_DIR=""
if [ -n "${TUMULT_INSTALL_DIR:-}" ]; then
    case "$TUMULT_INSTALL_DIR" in
        /*) INSTALL_DIR="$TUMULT_INSTALL_DIR" ;;
        *) fail "TUMULT_INSTALL_DIR must be a full path, not '$TUMULT_INSTALL_DIR'" ;;
    esac
else
    for dir in /usr/local/bin "$HOME/.local/bin" "${CARGO_HOME:-$HOME/.cargo}/bin" "$HOME/bin" /opt/homebrew/bin; do
        if on_path "$dir" && [ -d "$dir" ] && [ -w "$dir" ]; then
            INSTALL_DIR="$dir"
            break
        fi
    done
    # Nothing on the PATH is writable: install for this user, and say at the
    # end how to put the folder on the PATH.
    [ -n "$INSTALL_DIR" ] || INSTALL_DIR="$HOME/.local/bin"
fi

mkdir -p "$INSTALL_DIR" || fail "Cannot create $INSTALL_DIR"
cp "$TUMULT_BIN" "$INSTALL_DIR/$BINARY_NAME" || fail "Cannot write to $INSTALL_DIR"
cp "$TUMULT_DIR/target/release/tumult-net-proxyd" "$INSTALL_DIR/tumult-net-proxyd" \
    || fail "Cannot write to $INSTALL_DIR"
ok "Installed to $INSTALL_DIR/$BINARY_NAME"

# What the user's shell will find when they type `tumult`.
FOUND_BIN="$(command -v "$BINARY_NAME" 2>/dev/null || true)"

# ── Start Docker infrastructure ────────────────────────────────

if [ -n "$SKIP_FLAG" ]; then
    info "Skipping the Docker targets ($SKIP_FLAG=1)"
else
    info "Starting chaos targets and waiting for readiness..."
    make up-targets || fail "Docker targets failed to start; verification was not run"

    ok "Docker targets started"

    # ── Extract SSH key ────────────────────────────────────────

    info "Extracting SSH test key..."
    sleep 5
    make ssh-key 2>/dev/null || warn "SSH key extraction failed — sshd container may still be starting"
fi

# ── Verify ─────────────────────────────────────────────────────
#
# Verify against a self-contained experiment that ships with every checkout:
# `tumult init` writes the starter, which works on a file in the folder of its
# run (no Docker, no network, no root), so this succeeds on a clean clone with only Rust present.
# (The old code ran `experiment.toon`, which is produced by `tumult init` and is
# NOT committed — so a fresh clone failed here.)

info "Running self-contained CLI verification (no fault injection into Docker targets)..."
VERIFY_DIR="$(mktemp -d)"
VERIFY_OK=0
if ( cd "$VERIFY_DIR" \
        && "$TUMULT_BIN" init >/dev/null \
        && "$TUMULT_BIN" run experiment.toon --no-ingest >verify.log 2>&1 ); then
    VERIFY_OK=1
fi
tail -4 "$VERIFY_DIR/verify.log" 2>/dev/null || true
rm -rf "$VERIFY_DIR"
[ "$VERIFY_OK" -eq 1 ] || fail "Verification experiment failed"

# ── Demo stack ─────────────────────────────────────────────────
#
# The demo, Krönika (the web UI) with demo data and SigNoz: one stack, as
# `make demo` starts it. scripts/demo-up.sh says whether it pulls the
# images of a release or builds them from this clone. A failure here does
# not undo the install of the CLI.

DEMO_UP=0
if [ -n "$SKIP_FLAG" ]; then
    info "Skipping the demo stack ($SKIP_FLAG=1)"
else
    info "Starting the demo stack: the demo, the web UI and SigNoz (a long build the first time, unless it pulls the images of a release)..."
    if sh "$TUMULT_DIR/scripts/demo-up.sh" --start-only; then
        DEMO_UP=1
        ok "Demo stack started"
    else
        warn "The demo stack did not start. The CLI is installed; try again with: make demo"
    fi
fi

echo ""
ok "========================================="
ok "  Tumult is ready!"
ok "========================================="
echo ""
if ! on_path "$INSTALL_DIR"; then
    case "${SHELL:-}" in
        */zsh) RC_FILE="~/.zshrc" ;;
        */bash) RC_FILE="~/.bashrc" ;;
        *) RC_FILE="~/.profile" ;;
    esac
    warn "$INSTALL_DIR is not on your PATH. Run these two lines first:"
    echo "  echo 'export PATH=\"$INSTALL_DIR:\$PATH\"' >> $RC_FILE   # for new shells"
    echo "  export PATH=\"$INSTALL_DIR:\$PATH\"                      # for this shell"
    echo ""
elif [ "$FOUND_BIN" != "$INSTALL_DIR/$BINARY_NAME" ]; then
    warn "$FOUND_BIN comes first on your PATH, before the tumult just installed."
    warn "Remove it, or run $INSTALL_DIR/$BINARY_NAME"
    echo ""
fi

info "Quick start:"
echo "  cd $TUMULT_DIR    # the examples and plugins are in the clone"
echo "  tumult discover                              # list plugins and actions"
echo "  tumult run examples/redis-chaos.toon         # pause Redis, read the key back"
echo "  tumult run gamedays/pg-connection-kill.toon  # kill PostgreSQL connections"
echo "  tumult analyze --query 'SELECT * FROM experiments'  # SQL analytics"
echo "  tumult init                                  # create your own experiment"
echo ""
if [ "$DEMO_UP" -eq 1 ]; then
    sh "$TUMULT_DIR/scripts/demo-up.sh" --hints | sed '1{/^$/d;}'
else
    info "The demo stack, with the web UI Krönika and demo data:"
    echo "  make demo                                    # build and start it; it prints the addresses and the password"
fi
echo ""
if [ -n "$SKIP_FLAG" ]; then
    info "Docker targets: not started ($SKIP_FLAG=1)"
    echo "  make up-targets                              # start the Docker targets of the examples"
else
    info "Docker targets:"
    echo "  PostgreSQL:  localhost:15432  (tumult/tumult_test)"
    echo "  Redis:       localhost:16379"
    echo "  Kafka:       localhost:19092"
    echo "  SSH:         localhost:12222  (key: /tmp/tumult-test-key)"
fi
echo ""
info "Docs: https://tumult.rs"
echo ""
