"""Make the passwords of the DR lab pair once: dr-setup of the demo stack.

Three passwords, each in its own file of the volume dr-secrets:

    postgres-password     the superuser postgres: the backup and the restore
                          of a lesson, as the labs shell runs them
    replication-password  the role replicator, which the standby copies with
    app-password          the role orders_app of the orders app

A second start keeps each password, so a pair that keeps its data keeps
taking them. A file that a broken start left empty gets a new password.
Each file belongs to user 10001, the user of the pair, the orders app and
the labs shell, and only it may read the file. The control token of the
pair is the one chaos-setup writes for every lab target.

    DR_SECRETS_DIR  the folder to write to (default /secrets)
"""

import os
import secrets
import sys
from pathlib import Path

SECRETS_DIR = Path("/secrets")
SECRETS = ("postgres-password", "replication-password", "app-password")
# 24 random bytes give 32 characters of URL-safe text.
SIZE = 24
LAB_USER = 10001


def _write(path: Path) -> None:
    """Write a new password that only its owner may read."""
    if path.exists():
        path.unlink()
    descriptor = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o400)
    with os.fdopen(descriptor, "w") as handle:
        handle.write(secrets.token_urlsafe(SIZE))


def make_secrets(directory: Path) -> list[str]:
    """Make each password the folder lacks; the names of the ones made."""
    made = []
    for name in SECRETS:
        path = directory / name
        if not path.exists() or path.stat().st_size == 0:
            _write(path)
            made.append(name)
        os.chown(path, LAB_USER, LAB_USER)
        os.chmod(path, 0o400)
    # The lab user may enter the folder to read its files; no other user may.
    os.chown(directory, 0, LAB_USER)
    os.chmod(directory, 0o750)  # nosec B103
    return made


def main() -> int:
    directory = Path(os.environ.get("DR_SECRETS_DIR") or SECRETS_DIR)
    made = make_secrets(directory)
    kept = [name for name in SECRETS if name not in made]
    print(
        f"dr-setup: made {', '.join(made) or 'none'}; kept {', '.join(kept) or 'none'}"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
