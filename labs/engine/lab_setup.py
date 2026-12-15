"""Make the users of the learn labs in Krönika, and the token the labs send runs with.

The service lab-setup of docker/docker-compose.labs.yml runs this once
tumultd is healthy. With the bootstrap token of admin it makes three users:

    lab-runner  operator, every environment: the token of the labs. The
                daemon takes a journal only from a token with no
                environment scope, and each lab run names the environment lab.
    learner     operator, environment lab: the learner signs in to Krönika
                with it and sees the lab runs only.
    reviewer    approver, environment lab: verifies a record the learner
                submits, since the one who enters a record cannot verify it.

It mints a token for lab-runner and writes it to the token volume, which
only the labs read. It mints one for learner too: the drill of the DR lab
enters the record of the drill as learner, so the record names the one
who did it, and the token can do no more than learner can. The labs get
no token of reviewer: reviewer verifies the record in Krönika, so the
sign-off stays with another user. A token the daemon still knows is kept,
so a second start changes nothing. The labs never get the bootstrap token.

A user that is there keeps its password, and gets its role and environments
again. learner and reviewer sign in with the passwords of
LAB_LEARNER_PASSWORD and LAB_REVIEWER_PASSWORD, which make demo writes to
.env. Without one, that user is not made, and setup says so.

Settings: KRONIKA_URL (the daemon), KRONIKA_ADMIN_TOKEN (its bootstrap
token), LAB_TOKEN_DIR (the token volume), LAB_LEARNER_PASSWORD and
LAB_REVIEWER_PASSWORD.
"""

import json
import os
import sys
from pathlib import Path
from typing import NamedTuple
from urllib.error import HTTPError, URLError
from urllib.parse import quote
from urllib.request import HTTPRedirectHandler, ProxyHandler, Request, build_opener

TOKEN_NAME = "lab-runner.token"
TOKEN_USER = "lab-runner"
# The token the DR lab enters the record of a drill with.
LEARNER_TOKEN_NAME = "learner.token"
LEARNER = "learner"
TOKEN_PREFIX = "kro_"
# The labs run as 10001; the token is theirs, the folder stays root's.
LAB_OWNER = (10001, 10001)
DIRECTORY_OWNER = (0, 10001)
TIMEOUT_S = 10


class LabUser(NamedTuple):
    """A user of the labs in Krönika, with the setting that holds its password."""

    name: str
    role: str
    environments: list[str]
    password_setting: str | None


USERS = (
    LabUser(TOKEN_USER, "operator", [], None),
    LabUser(LEARNER, "operator", ["lab"], "LAB_LEARNER_PASSWORD"),
    LabUser("reviewer", "approver", ["lab"], "LAB_REVIEWER_PASSWORD"),
)


class _NoRedirect(HTTPRedirectHandler):
    """Answer a redirect as it is: the admin token goes to the daemon only."""

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


OPENER = build_opener(ProxyHandler({}), _NoRedirect())


def main() -> None:
    passwords = {
        user.name: os.environ.get(user.password_setting, "")
        for user in USERS
        if user.password_setting
    }
    try:
        said = provide(
            os.environ["KRONIKA_URL"].rstrip("/"),
            os.environ["KRONIKA_ADMIN_TOKEN"],
            Path(os.environ["LAB_TOKEN_DIR"]),
            passwords,
            owner=LAB_OWNER,
            dir_owner=DIRECTORY_OWNER,
        )
    except RuntimeError as exc:
        print(f"lab-setup: {exc}", file=sys.stderr)
        raise SystemExit(1) from None
    for line in said:
        print(f"lab-setup: {line}")


def provide(
    url: str,
    admin_token: str,
    directory: Path,
    passwords: dict[str, str],
    *,
    owner: tuple[int, int],
    dir_owner: tuple[int, int],
) -> list[str]:
    """Make the users and the token of the labs; what was done, line by line."""
    os.chown(directory, *dir_owner)
    # The labs read the folder as group 10001, and only they do.
    os.chmod(directory, 0o750)  # nosec B103
    client = _Client(url, admin_token)
    listed = client.users()
    said: list[str] = []
    ids: dict[str, str] = {}
    for user in USERS:
        password = passwords.get(user.name, "") if user.password_setting else ""
        if user.name not in listed and user.password_setting and not password:
            said.append(
                f"did not make the user {user.name}: {user.password_setting} is "
                "empty (make demo writes it to .env)"
            )
            continue
        ids[user.name] = _user(client, user, password, listed, said)
    said.append(
        _token(client, directory / TOKEN_NAME, USERS[0], ids[TOKEN_USER], owner)
    )
    if LEARNER in ids:
        said.append(
            _token(
                client, directory / LEARNER_TOKEN_NAME, USERS[1], ids[LEARNER], owner
            )
        )
    return said


def _where(user: LabUser) -> str:
    if not user.environments:
        return "every environment"
    return "environment " + ", ".join(user.environments)


def _user(
    client: "_Client",
    user: LabUser,
    password: str,
    listed: dict[str, str],
    said: list[str],
) -> str:
    """The id of `user`, made when it is not there; its role and scopes set."""
    if user.name not in listed:
        made = client.make_user(user, password)
        if made is not None:
            said.append(f"made the user {user.name} ({user.role}, {_where(user)})")
            return made
        listed.update(client.users())
        if user.name not in listed:
            raise RuntimeError(
                f"Krönika says {user.name} exists, but does not list the user "
                f"{user.name}"
            )
    user_id = listed[user.name]
    client.call(
        f"/api/users/{quote(user_id)}/role",
        {"role": user.role},
        "set the role of " + user.name,
    )
    client.call(
        f"/api/users/{quote(user_id)}/scopes",
        {"environments": user.environments},
        "set the environments of " + user.name,
    )
    said.append(f"set the role and environments of {user.name}")
    return user_id


def _token(
    client: "_Client",
    path: Path,
    user: LabUser,
    user_id: str,
    owner: tuple[int, int],
) -> str:
    """Keep the token of `user` the daemon knows, or write a new one."""
    if path.is_file() and client.knows(path.read_text(encoding="utf-8").strip(), user):
        return f"kept the token of {user.name}"
    status, answer = client.request(
        "/api/tokens", {"name": user.name, "user_id": user_id}
    )
    token = answer.get("token")
    if (
        status != 201
        or not isinstance(token, str)
        or not token.startswith(TOKEN_PREFIX)
    ):
        raise RuntimeError(_refusal(f"mint the token of {user.name}", status, answer))
    _publish(path, token, owner)
    if user.name == LEARNER:
        return f"made the token of {LEARNER} for the drill of the DR lab"
    return f"made the token of {user.name} for the labs"


def _refusal(step: str, status: int, answer: dict) -> str:
    reason = answer.get("error") or "no reason given"
    return f"Krönika refused to {step}: HTTP {status}: {reason}"


class _Client:
    """The calls setup makes to the daemon, each with the admin token."""

    def __init__(self, url: str, admin_token: str) -> None:
        self.url = url
        self.admin_token = admin_token

    def users(self) -> dict[str, str]:
        """The id of each user, by name."""
        status, answer = self.request("/api/users")
        users = answer.get("users")
        if status != 200 or not isinstance(users, list):
            raise RuntimeError(_refusal("list the users", status, answer))
        return {
            str(u.get("username")): str(u.get("id"))
            for u in users
            if isinstance(u, dict)
        }

    def make_user(self, user: LabUser, password: str) -> str | None:
        """The id of the new user; None when the daemon says it exists."""
        payload: dict = {
            "username": user.name,
            "role": user.role,
            "env_scopes": user.environments,
        }
        if password:
            payload["password"] = password
        status, answer = self.request("/api/users", payload)
        if status == 409:
            return None
        user_id = answer.get("id")
        if status != 201 or not isinstance(user_id, str):
            raise RuntimeError(_refusal(f"make the user {user.name}", status, answer))
        return user_id

    def call(self, path: str, payload: dict, step: str) -> None:
        status, answer = self.request(path, payload)
        if status != 200:
            raise RuntimeError(_refusal(step, status, answer))

    def knows(self, token: str, user: LabUser) -> bool:
        """Whether the daemon knows `token` as `user`, with its role and
        environments."""
        if not token.startswith(TOKEN_PREFIX):
            return False
        status, me = self.request("/api/me", token=token)
        return (
            status == 200
            and me.get("authenticated") is True
            and me.get("username") == user.name
            and me.get("role") == user.role
            and me.get("env_scopes") == user.environments
        )

    def request(
        self, path: str, payload: dict | None = None, *, token: str | None = None
    ) -> tuple[int, dict]:
        """GET, or POST `payload`; the status and the JSON answer."""
        request = Request(
            self.url + path,
            data=None if payload is None else json.dumps(payload).encode(),
            headers={"Content-Type": "application/json"},
            method="GET" if payload is None else "POST",
        )
        request.add_unredirected_header(
            "Authorization", "Bearer " + (token or self.admin_token)
        )
        try:
            # KRONIKA_URL is the fixed http address of tumultd in the compose file.
            with OPENER.open(request, timeout=TIMEOUT_S) as response:  # nosec B310
                return response.status, _json(response.read())
        except HTTPError as exc:
            return exc.code, _json(exc.read())
        except (URLError, OSError) as exc:
            reason = getattr(exc, "reason", exc)
            raise RuntimeError(
                f"Krönika at {self.url} did not answer ({reason})"
            ) from exc


def _json(data: bytes) -> dict:
    try:
        value = json.loads(data)
    except ValueError:
        return {}
    return value if isinstance(value, dict) else {}


def _publish(path: Path, token: str, owner: tuple[int, int]) -> None:
    """Write the token for the labs alone, in one step."""
    temporary = path.with_name(path.name + ".tmp")
    temporary.unlink(missing_ok=True)
    descriptor = os.open(temporary, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(descriptor, "w") as handle:
        handle.write(token + "\n")
    os.chmod(temporary, 0o600)
    os.chown(temporary, *owner)
    temporary.replace(path)


if __name__ == "__main__":
    main()
