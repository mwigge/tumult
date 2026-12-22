#!/usr/bin/env python3
"""Give your own AI agent a token for tumult-mcp of the running demo stack.

    make mcp-token

An agent acts as the user its token names, with the role and environments
of that user and no more. This makes the user demo-agent in Krönika, an
operator of every environment, when it is not there. Then it makes a token
for MCP of that user and prints it once, with the settings of an MCP client.
The token opens tumult-mcp, not the web UI. It ends after 30 days, or when
admin revokes it on the Users page of Krönika.

It asks Krönika with KRONIKA_BOOTSTRAP_TOKEN of .env, on the port of .env.
"""

import json
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
# The settings of the stack follow .env: scripts/proof/ports.py reads them.
sys.path.insert(0, str(ROOT / "scripts/proof"))
import ports  # noqa: E402

USER = "demo-agent"
ROLE = "operator"
TOKEN_NAME = "make mcp-token"
TIMEOUT_S = 10
DAY_NS = 86_400 * 1_000_000_000


class Refused(RuntimeError):
    """Krönika made no token: the message says why."""


def ask(base, admin, path, body=None):
    """The status and the JSON answer of Krönika: GET, or POST of `body`."""
    data = None if body is None else json.dumps(body).encode()
    headers = {"Authorization": f"Bearer {admin}", "Content-Type": "application/json"}
    request = urllib.request.Request(base + path, data=data, headers=headers)
    try:
        with urllib.request.urlopen(request, timeout=TIMEOUT_S) as answer:
            return answer.status, json.loads(answer.read())
    except urllib.error.HTTPError as error:
        text = error.read().decode(errors="replace")
        try:
            return error.code, json.loads(text)
        except ValueError:
            return error.code, {"error": text or "no reason given"}
    except (OSError, ValueError) as error:
        raise Refused(
            f"Krönika did not answer at {base} ({error}). Start the stack: make demo"
        ) from error


def expect(step, wanted, answered):
    """The answer, when its status is `wanted`; else Refused with the reason."""
    status, answer = answered
    if status != wanted:
        raise Refused(
            f"Krönika refused to {step}: HTTP {status}: {answer.get('error')}"
        )
    return answer


def user_id(base, admin):
    """The id of demo-agent, made when it is not there."""
    made = ask(base, admin, "/api/users", {"username": USER, "role": ROLE})
    if made[0] != 409:
        return expect(f"make the user {USER}", 201, made)["id"]
    listed = expect("list the users", 200, ask(base, admin, "/api/users"))
    return next(u["id"] for u in listed["users"] if u["username"] == USER)


def make_token(base, admin):
    """The token and the days it lives."""
    body = {"name": TOKEN_NAME, "user_id": user_id(base, admin), "kind": "mcp"}
    made = expect("make the token", 201, ask(base, admin, "/api/tokens", body))
    return made["token"], round((made["expires_at_ns"] - time.time_ns()) / DAY_NS)


def main():
    admin = ports.from_env_file("KRONIKA_BOOTSTRAP_TOKEN", ROOT / ".env")
    if not admin:
        print(
            "There is no KRONIKA_BOOTSTRAP_TOKEN in .env. Start the stack: make demo",
            file=sys.stderr,
        )
        return 1
    try:
        token, days = make_token(ports.url("KRONIKA_HOST_HTTP_PORT", ""), admin)
    except Refused as error:
        print(error, file=sys.stderr)
        return 1
    server = {
        "type": "http",
        "url": f"http://localhost:{ports.port('TUMULT_MCP_PORT')}/mcp",
        "headers": {"Authorization": f"Bearer {token}"},
    }
    print(f"A token for your agent, as the user {USER} ({ROLE}), for {days} days.")
    print("It is shown once. Put this in the settings of your MCP client:\n")
    print(json.dumps({"mcpServers": {"tumult-demo": server}}, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
