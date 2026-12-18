"""The images of the DR lab targets agree with their programs and stay hardened."""

import importlib.util
import os
import re
import sys
from pathlib import Path

ROOT = Path(__file__).parents[1]
POSTGRES = ROOT / "targets/postgres"
ORDERS = ROOT / "targets/orders"

spec = importlib.util.spec_from_file_location("lab_pgctl_image", POSTGRES / "pgctl.py")
pgctl = importlib.util.module_from_spec(spec)
# A dataclass looks its module up by name.
sys.modules[spec.name] = pgctl
spec.loader.exec_module(pgctl)


def test_the_postgres_image_runs_the_control_program_as_the_lab_user():
    dockerfile = (POSTGRES / "Dockerfile").read_text()
    assert "USER 10001:10001" in dockerfile
    assert 'ENTRYPOINT ["python3", "/opt/lab/pgctl.py"]' in dockerfile
    assert 'CMD ["python3", "/opt/lab/pgctl.py", "check"]' in dockerfile
    assert "ENV PGDATA=/var/lib/postgresql/data/pgdata" in dockerfile
    defaults = pgctl.Settings.from_env({"LAB_PG_ROLE": "primary"})
    assert str(defaults.pgdata) == "/var/lib/postgresql/data/pgdata"


def test_the_postgres_image_starts_from_a_base_pinned_by_its_digest():
    dockerfile = (POSTGRES / "Dockerfile").read_text()
    bases = re.findall(r"^FROM (\S+)", dockerfile, re.M)
    assert bases
    for base in bases:
        assert re.fullmatch(r"postgres:16-alpine@sha256:[0-9a-f]{64}", base), base


def test_the_server_command_reads_the_rules_the_image_installs():
    dockerfile = (POSTGRES / "Dockerfile").read_text()
    installed = re.search(r"COPY --chmod=0444 lab-hba.conf (\S+)", dockerfile)
    assert installed is not None
    assert f"hba_file={installed[1]}" in pgctl.SERVER_COMMAND
    assert pgctl.SERVER_COMMAND[:2] == ("docker-entrypoint.sh", "postgres")


def test_every_login_to_the_pair_needs_a_password():
    rules = [
        line.split()
        for line in (POSTGRES / "lab-hba.conf").read_text().splitlines()
        if line.strip() and not line.startswith("#")
    ]
    assert rules
    assert all(rule[-1] == "scram-sha-256" for rule in rules)
    replication = [rule for rule in rules if rule[1] == "replication"]
    assert replication == [
        ["host", "replication", "replicator", "all", "scram-sha-256"]
    ]


def test_the_first_start_script_runs_and_keeps_passwords_off_the_command_line():
    script = POSTGRES / "initdb/10-lab-roles.sh"
    text = script.read_text()
    assert os.access(script, os.X_OK)
    assert "\\getenv replication_password LAB_REPLICATION_PASSWORD" in text
    assert "\\getenv app_password LAB_APP_PASSWORD" in text
    assert "--set=replication_password" not in text
    assert "GRANT SELECT, INSERT ON orders TO orders_app;" in text


def test_the_orders_image_is_pinned_and_runs_as_the_lab_user():
    dockerfile = (ORDERS / "Dockerfile").read_text()
    assert re.search(r"^FROM python:3\.13-slim@sha256:[0-9a-f]{64}$", dockerfile, re.M)
    assert "USER 10001:10001" in dockerfile
    requirements = [
        line
        for line in (ORDERS / "requirements.txt").read_text().splitlines()
        if line and not line.startswith("#")
    ]
    assert requirements
    assert all(
        re.fullmatch(r"[A-Za-z0-9_.-]+==[0-9][0-9A-Za-z.]*", line)
        for line in requirements
    )
