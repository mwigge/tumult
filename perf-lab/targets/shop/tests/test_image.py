"""The shop image keeps the hardening of the chaos lab target."""

import ast
import sys
from pathlib import Path

HERE = Path(__file__).parents[1]
CHAOS_TARGET = HERE.parents[2] / "chaos-lab/targets/api/Dockerfile"


def lines(path: Path) -> list[str]:
    return [line.strip() for line in path.read_text().splitlines() if line.strip()]


def test_the_image_starts_from_the_pinned_base_of_the_chaos_lab_target():
    base = lines(HERE / "Dockerfile")[0]
    assert base.startswith("FROM python:3.12-slim@sha256:")
    assert base == lines(CHAOS_TARGET)[0]


def test_the_image_runs_as_a_user_without_root_and_writes_no_bytecode():
    dockerfile = lines(HERE / "Dockerfile")
    assert "USER 10001:10001" in dockerfile
    assert dockerfile.index("USER 10001:10001") > max(
        index for index, line in enumerate(dockerfile) if line.startswith("COPY")
    )
    assert "PYTHONDONTWRITEBYTECODE=1" in dockerfile[1]
    assert dockerfile[-1] == 'CMD ["python", "/app/server.py"]'


def test_the_image_holds_the_two_modules_and_nothing_else():
    assert "COPY shop.py server.py /app/" in lines(HERE / "Dockerfile")
    assert lines(HERE / ".dockerignore") == ["*", "!shop.py", "!server.py"]


def test_the_shop_needs_nothing_but_the_standard_library():
    for name in ("shop.py", "server.py"):
        tree = ast.parse((HERE / name).read_text())
        imported = {
            alias.name.split(".")[0]
            for node in ast.walk(tree)
            if isinstance(node, ast.Import)
            for alias in node.names
        } | {
            node.module.split(".")[0]
            for node in ast.walk(tree)
            if isinstance(node, ast.ImportFrom) and node.module
        }
        assert imported - sys.stdlib_module_names <= {"shop"}, name
