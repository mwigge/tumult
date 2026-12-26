"""The labs image: Tumult built from this workspace, its plugins, the pinned
tools, and the labs shell."""

import re
from pathlib import Path

REPO = Path(__file__).resolve().parents[3]
DOCKERFILE = REPO / "labs/engine/Dockerfile"


def instructions(path: Path) -> list[str]:
    """The instructions of a Dockerfile, one line each, comments left out."""
    text = re.sub(r"\\\n\s*", " ", path.read_text())
    return [
        " ".join(line.split())
        for line in text.splitlines()
        if line.strip() and not line.lstrip().startswith("#")
    ]


def stage(lines: list[str], name: str) -> list[str]:
    """The instructions of the build stage `name`, its FROM first."""
    start = next(i for i, line in enumerate(lines) if line.endswith(f" AS {name}"))
    end = next(
        (i for i in range(start + 1, len(lines)) if lines[i].startswith("FROM ")),
        len(lines),
    )
    return lines[start:end]


def test_tumult_comes_from_the_tumult_image_so_the_stack_builds_rust_once():
    # make demo builds the image tumult first, or pulls it with the images
    # of a release: the labs image then builds no Rust of its own.
    lines = instructions(DOCKERFILE)
    assert lines[0] == "ARG TUMULT_IMAGE=tumult"
    assert stage(lines, "tumult") == ["FROM ${TUMULT_IMAGE} AS tumult"]
    assert not any("cargo" in line for line in lines)


def test_the_tumult_image_has_tumult_and_its_network_helper_where_labs_copy_them():
    tumult = instructions(REPO / "docker/Dockerfile.tumult")
    for binary in ("tumult", "tumult-net-proxyd"):
        copy = f"COPY --from=builder /build/target/release/{binary} /usr/local/bin/"
        assert copy in tumult


def test_the_runtime_is_the_python_base_of_the_chaos_lab():
    chaos = instructions(REPO / "chaos-lab/agent/Dockerfile")
    base = next(line for line in chaos if line.startswith("FROM python:")).split()[1]
    runtime = stage(instructions(DOCKERFILE), "runtime")
    assert runtime[0] == f"FROM {base} AS runtime"


def test_tumult_its_network_helper_and_plugins_are_in_the_image():
    runtime = stage(instructions(DOCKERFILE), "runtime")
    for line in (
        "COPY --from=tumult /usr/local/bin/tumult /usr/local/bin/tumult",
        "COPY --from=tumult /usr/local/bin/tumult-net-proxyd"
        " /usr/local/bin/tumult-net-proxyd",
        "COPY plugins/ /opt/tumult/plugins/",
    ):
        assert line in runtime
    # Tumult runs its plugins from the binary and reads no plugin folder.
    env = " ".join(line for line in runtime if line.startswith("ENV "))
    assert "TUMULT_PLUGIN_PATH" not in env


def test_the_pinned_tools_are_installed_and_psql_16_comes_first_on_the_path():
    runtime = stage(instructions(DOCKERFILE), "runtime")
    install = next(
        line
        for line in runtime
        if line.startswith("RUN ") and "install_tools.py" in line
    )
    assert install.startswith("RUN python /tmp/install_tools.py /usr/local/bin ")
    assert "apt-get install -y --no-install-recommends /tmp/debs/" in install
    assert "oha --version" in install
    assert "psql --version" in install
    env = " ".join(line for line in runtime if line.startswith("ENV "))
    path = re.search(r"\bPATH=(\S+)", env)[1]
    assert path.split(":")[0] == "/usr/lib/postgresql/16/bin"


def test_the_performance_dr_and_resilience_labs_are_left_out_of_the_main_context():
    # Their own named contexts, so a change of a lesson builds no Rust again.
    ignored = (REPO / ".dockerignore").read_text().splitlines()
    assert "perf-lab/" in ignored
    assert "dr-lab/" in ignored
    assert "resilience-lab/" in ignored


def test_the_image_has_the_resilience_lab_with_its_lesson_its_slo_and_its_page():
    runtime = stage(instructions(DOCKERFILE), "runtime")
    # The app, its lesson, its experiment, its SLO file, its page and its
    # step program; it has no target of its own.
    assert "COPY --from=resilience reslab/ /app/reslab/" in runtime


def test_the_image_has_the_dr_lab_with_its_lessons_and_its_page():
    runtime = stage(instructions(DOCKERFILE), "runtime")
    # The app, its lessons, its experiments, its page and its step program;
    # the targets of the pair are images of their own.
    assert "COPY --from=dr drlab/ /app/drlab/" in runtime
    assert not any("targets" in line for line in runtime if "--from=dr " in line)


def test_the_shell_the_kit_the_tour_and_the_chaos_lab_run_as_the_lab_user():
    runtime = stage(instructions(DOCKERFILE), "runtime")
    for line in (
        "COPY --from=kit labkit/ /app/labkit/",
        "COPY --from=chaos agent/ /app/chaos/agent/",
        "COPY --from=chaos web/ /app/chaos/web/",
        "COPY --from=perf perflab/ /app/perflab/",
        "COPY labs/engine/tour/ /app/tour/",
        "COPY labs/engine/labs_app.py /app/labs_app.py",
    ):
        assert line in runtime
    requirements = next(line for line in runtime if "requirements.txt" in line)
    assert requirements.startswith("COPY --from=chaos agent/requirements.txt ")
    assert "USER 10001:10001" in runtime
    command = runtime[-1]
    assert command.startswith('CMD ["python", "-m", "uvicorn", "labs_app:app"')
    assert '"--no-proxy-headers"' in command
    env = " ".join(line for line in runtime if line.startswith("ENV "))
    assert "PYTHONPATH=/app:/app/chaos" in env


def test_the_shell_reads_the_lab_table_of_the_repository_in_the_image():
    runtime = stage(instructions(DOCKERFILE), "runtime")
    assert "COPY labs/labs.json /app/labs.json" in runtime
    env = " ".join(line for line in runtime if line.startswith("ENV "))
    assert "LAB_TABLE=/app/labs.json" in env.split()
