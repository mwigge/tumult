"""Provision the sandbox credential automatically; API keys are never stored here."""

import os
import secrets
from pathlib import Path

CONTROL_DIR = Path("/control")
# The labs refuse a control token of fewer characters (labkit.runs).
MIN_TOKEN = 32


def main(directory: Path = CONTROL_DIR) -> None:
    token = directory / "token"
    # A token that a broken start left empty or short is written again. Its
    # size, not its text: setup runs with no DAC capability, and the token
    # belongs to the lab user with mode 0600.
    if token.exists() and token.stat().st_size < MIN_TOKEN:
        token.unlink()
    if not token.exists():
        descriptor = os.open(token, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        with os.fdopen(descriptor, "w") as handle:
            handle.write(secrets.token_urlsafe(48))
    os.chown(token, 10001, 10001)
    os.chmod(token, 0o600)
    # Keep the directory owned by setup so a subsequent setup can validate ownership.
    os.chown(directory, 0, 10001)
    # Shared control directory permits only the runtime group to traverse it.
    os.chmod(directory, 0o750)  # nosec B103


if __name__ == "__main__":
    main()
