#!/usr/bin/env python3
"""The host ports of the demo stack, and the password of its people, as .env
sets them.

Each host port of the stack is a setting, such as LABS_PORT. The value of
the environment comes first, then the one of .env at the root of the
repository, then the default of .env.example: the order that make demo and
docker compose read them in. The proofs, demo/proof/validate.py and make
dashboards ask this file, so none names a port of its own.

    python3 scripts/proof/ports.py LABS_PORT        prints 8088, or the setting
"""

import os
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
# The setting of each host port of the stack, and its default.
DEFAULTS = {
    "DEMO_POSTGRES_PORT": 5433,
    "DEMO_APP_PORT": 8080,
    "DEMO_SSH_PORT": 2222,
    "SIGNOZ_PORT": 3301,
    "DYNATRACE_STAND_IN_PORT": 3302,
    "INCIDENT_STAND_INS_PORT": 3303,
    "COLLECTOR_METRICS_PORT": 18888,
    "TUMULT_MCP_PORT": 3100,
    "KRONIKA_HOST_GRPC_PORT": 14317,
    "KRONIKA_HOST_HTTP_PORT": 14318,
    "LABS_PORT": 8088,
}


def from_env_file(name, env_file):
    """The last value of `name` in the file, or None."""
    if not env_file.is_file():
        return None
    found = None
    for line in env_file.read_text().splitlines():
        key, sep, value = line.partition("=")
        if sep and key.strip() == name:
            found = value.strip()
    return found or None


def password(env_file=None):
    """The password of every person of a new demo: DEMO_PASSWORD, or admin."""
    env_file = ROOT / ".env" if env_file is None else env_file
    return from_env_file("DEMO_PASSWORD", env_file) or "admin"


def port(name, environ=None, env_file=None):
    """The host port of the setting `name`."""
    environ = os.environ if environ is None else environ
    env_file = ROOT / ".env" if env_file is None else env_file
    given = environ.get(name) or from_env_file(name, env_file)
    if not given:
        return DEFAULTS[name]
    if not given.isdigit():
        raise ValueError(f"{name} must be a port number, not {given!r}")
    return int(given)


def url(name, path="/"):
    """The address on this machine of the port of the setting `name`."""
    return f"http://127.0.0.1:{port(name)}{path}"


def main(argv):
    if len(argv) != 2 or argv[1] not in DEFAULTS:
        print(f"usage: {argv[0]} {'|'.join(DEFAULTS)}", file=sys.stderr)
        return 2
    print(port(argv[1]))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
