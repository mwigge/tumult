"""labs/labs.json, the one lab table of the demo stack, agrees with the
compose files, the lessons of each lab and the environment of its runs."""

import importlib.util
import json
import re
import sys
from pathlib import Path
from urllib.parse import urlsplit

import pytest

from labkit.manifest import gameday_files
from labkit.table import load_table
from labkit.testing import load_compose
from tour.lessons import LESSONS as TOUR_LESSONS
from tour.lessons import in_repo

REPO = Path(__file__).resolve().parents[3]
TABLE = REPO / "labs/labs.json"
LABS_FILE = REPO / "docker/docker-compose.labs.yml"
STACK = [
    REPO / "docker/docker-compose.demo.yml",
    REPO / "docker/docker-compose.kronika.yml",
    LABS_FILE,
]
CHAOS = REPO / "chaos-lab/agent"
PERF = REPO / "perf-lab/perflab"
DR = REPO / "dr-lab/drlab"
RESILIENCE = REPO / "resilience-lab/reslab"
# The services of the labs shell itself, which no lab owns, and tumultd of
# Krönika, to which the labs file adds what the demo experiments need, with
# the proxy it reaches Docker through.
SHELL_SERVICES = {"labs", "lab-setup", "tumultd", "docker-proxy"}


@pytest.fixture(scope="module")
def labs():
    return load_table(TABLE)


@pytest.fixture(scope="module")
def stack():
    """The services and the named volumes of the one stack, by name."""
    services, volumes = {}, set()
    for path in STACK:
        compose = load_compose(path)
        services.update(compose["services"])
        volumes.update(compose.get("volumes") or {})
    return services, volumes


def mounted(service: dict) -> set[str]:
    """The named volumes a service mounts."""
    names = set()
    for volume in service.get("volumes", []):
        source = str(volume).split(":", 1)[0]
        if re.fullmatch(r"[a-z0-9][a-z0-9_.-]*", source):
            names.add(source)
    return names


def test_the_table_of_the_stack_has_the_tour_and_the_chaos_perf_dr_and_resilience_labs(
    labs,
):
    assert [(lab.id, lab.path, lab.kind, lab.environment) for lab in labs.labs] == [
        ("tour", "tour", "tour", "demo"),
        ("chaos", "chaos", "kit", "lab"),
        ("perf", "perf", "predict", "lab"),
        ("dr", "dr", "predict", "lab"),
        ("resilience", "resilience", "predict", "lab"),
    ]


def test_the_resilience_lab_owns_no_service_and_uses_the_perf_dr_and_chaos_labs(
    labs,
):
    resilience = labs.lab("resilience")
    assert (resilience.services, resilience.volumes) == ((), ())
    assert resilience.uses == ("perf", "dr", "chaos")
    # make lab-reset LAB=resilience starts the targets it uses from new.
    reach = labs.reach("resilience")
    assert reach.services == (
        labs.lab("perf").services + labs.lab("dr").services + labs.lab("chaos").services
    )
    assert reach.volumes == labs.lab("dr").volumes


def test_reset_on_the_resilience_page_puts_the_shop_alone_ends_the_fault_and_resets_the_pair(
    labs,
):
    calls = [
        (call.service, call.path, call.body, call.auth, call.timeout_s)
        for call in labs.lab("resilience").reset
    ]
    # The shop first, so a failed reset of the pair leaves the performance
    # lab a shop that works alone; then the reset of the chaos page, which
    # ends a fault of the payment provider; then the reset of the DR page.
    assert calls[0] == ("shop", "/admin/build", {"build": "1.0.0"}, "control", 30)
    chaos, dr = (
        [
            (call.service, call.path, call.body, call.auth, call.timeout_s)
            for call in labs.lab(name).reset
        ]
        for name in ("chaos", "dr")
    )
    assert calls[1:2] == chaos
    assert calls[2:] == dr


def test_lab_check_runs_the_resilience_lessons_with_the_right_prediction(labs):
    lessons = json.loads((RESILIENCE / "lessons.json").read_text())["lessons"]
    lessons = sorted(lessons, key=lambda lesson: lesson["order"])
    # lab-check runs each lesson and finds its run in Krönika. Read the
    # evidence runs nothing, so lab-check has no run of it to find, and it
    # answers no question, so the lesson after it stays locked: the proof
    # of the resilience lab answers it, checks its answers in Krönika, and
    # runs From budget to evidence.
    read = [lesson["id"] for lesson in lessons if lesson.get("kind") == "read"]
    assert read == ["read-the-evidence"]
    lessons = lessons[: [lesson["id"] for lesson in lessons].index(read[0])]
    right = [
        (lesson["id"], lesson["predict"]["choices"].index(lesson["predict"]["answer"]))
        for lesson in lessons
    ]
    resilience = labs.lab("resilience")
    assert [(lesson.lesson, lesson.choice) for lesson in resilience.check] == right
    assert right == [
        ("payday-failover", 1),
        ("slow-third-party", 1),
        ("timeout-and-fallback", 2),
        ("the-gameday", 0),
    ]
    for lesson in lessons:
        path = RESILIENCE / lesson["experiment"]
        # A GameDay runs in the environment of the experiments it names.
        for experiment in gameday_files(path) or (path,):
            text = experiment.read_text()
            assert "  environment: lab\n" in text, (lesson["id"], experiment.name)


def test_the_dr_lab_owns_its_pair_its_orders_app_and_the_data_of_the_pair(labs):
    dr = labs.lab("dr")
    assert dr.services == ("dr-setup", "lab-pg-primary", "lab-pg-standby", "dr-orders")
    # make lab-reset LAB=dr starts the pair from an empty volume. The
    # passwords stay, since the labs shell reads them too.
    assert dr.volumes == ("dr-primary-data", "dr-standby-data")


def test_reset_on_the_dr_page_makes_the_pair_a_primary_and_a_standby_again(labs):
    calls = [
        (call.service, call.method, call.path, call.body, call.auth)
        for call in labs.lab("dr").reset
    ]
    # The standby stops first, so two servers never take writes at once.
    # Last, the reset checks that the orders app works again, so a pair that
    # came back without the orders database says to reset from new.
    assert calls == [
        ("lab-pg-standby", "POST", "/stop", {"mode": "fast"}, "control"),
        ("lab-pg-primary", "POST", "/start", {}, "control"),
        ("lab-pg-standby", "POST", "/reset", {}, "control"),
        ("dr-orders", "GET", "/health", {}, "none"),
    ]
    # Each call waits as long as the control program of the pair may take.
    settings = pgctl_settings()
    start, reset = labs.lab("dr").reset[1:3]
    assert start.timeout_s > settings.start_timeout_s
    # A reset stops the standby, copies the primary, then starts it again.
    assert reset.timeout_s > (
        settings.stop_grace_s + settings.copy_timeout_s + settings.start_timeout_s
    )


def pgctl_settings():
    """The default limits of the control program of the lab Postgres image."""
    path = REPO / "dr-lab/targets/postgres/pgctl.py"
    spec = importlib.util.spec_from_file_location("pgctl", path)
    pgctl = importlib.util.module_from_spec(spec)
    sys.modules["pgctl"] = pgctl
    spec.loader.exec_module(pgctl)
    return pgctl.Settings(
        role="primary",
        pgdata=Path("pgdata"),
        runtime_dir=Path("run"),
        server_command=(),
    )


def test_lab_check_runs_each_dr_lesson_in_order_with_the_right_prediction(labs):
    lessons = json.loads((DR / "lessons.json").read_text())["lessons"]
    # lab-check runs the lessons with a run. The drill by hand and Read it
    # like an auditor run no experiment, and wait for the reviewer or for a
    # plan in Krönika: the live proof of the DR lab (scripts/proof/dr-lab)
    # does them.
    drills = [lesson["id"] for lesson in lessons if lesson.get("kind") == "read"]
    assert drills == ["manual-drill", "auditor"]
    lessons = [lesson for lesson in lessons if lesson.get("kind") != "read"]
    right = [
        (lesson["id"], lesson["predict"]["choices"].index(lesson["predict"]["answer"]))
        for lesson in sorted(lessons, key=lambda lesson: lesson["order"])
    ]
    dr = labs.lab("dr")
    assert [(lesson.lesson, lesson.choice) for lesson in dr.check] == right
    assert right == [
        ("backup-restore", 1),
        ("rto-rpo", 1),
        ("missed-target", 1),
        ("switchover", 0),
        ("failover", 2),
    ]
    for lesson in lessons:
        text = (DR / lesson["experiment"]).read_text()
        assert "  environment: lab\n" in text, lesson["id"]


def test_every_service_of_the_table_is_a_service_of_the_stack(labs, stack):
    services, _ = stack
    for lab in labs.labs:
        for name in lab.services:
            assert name in services, f"{lab.id}: {name}"


def test_every_lab_service_of_the_labs_file_belongs_to_a_lab_of_the_table(labs):
    owned = {name for lab in labs.labs for name in lab.services}
    services = set(load_compose(LABS_FILE)["services"]) - SHELL_SERVICES
    assert services - owned == set()


def test_a_volume_of_a_lab_is_in_the_stack_and_no_other_service_mounts_it(labs, stack):
    services, volumes = stack
    for lab in labs.labs:
        for volume in lab.volumes:
            assert volume in volumes, f"{lab.id}: {volume}"
            users = {
                name for name, block in services.items() if volume in mounted(block)
            }
            assert users <= set(lab.services), f"{lab.id}: {volume} {users}"


def test_a_volume_that_only_one_lab_mounts_is_a_volume_of_that_lab(labs, stack):
    # Else make lab-reset would start that lab again with its old data.
    services, _ = stack
    for lab in labs.labs:
        mine = set().union(*(mounted(services[name]) for name in lab.services))
        for volume in mine:
            users = {
                name for name, block in services.items() if volume in mounted(block)
            }
            if users <= set(lab.services):
                assert volume in lab.volumes, f"{lab.id}: {volume}"


def test_each_soft_reset_reaches_a_target_of_its_lab_through_the_shell(labs, stack):
    services, _ = stack
    environment = services["labs"]["environment"]
    for lab in labs.labs:
        for call in lab.reset:
            assert call.base in environment, f"{lab.id}: {call.base}"
            url = urlsplit(environment[call.base])
            assert url.hostname == call.service, f"{lab.id}: {call}"
            assert call.service in labs.reach(lab.id).services
    # The chaos lab resets the same target its runs break.
    chaos = labs.lab("chaos")
    assert [call.base for call in chaos.reset] == ["LAB_TARGET_URL"]
    assert [(call.path, call.auth) for call in chaos.reset] == [("/reset", "control")]


def test_lab_check_runs_every_lesson_of_the_chaos_lab(labs):
    lessons = json.loads((CHAOS / "lessons.json").read_text())["lessons"]
    chaos = labs.lab("chaos")
    assert [lesson.lesson for lesson in chaos.check] == [
        lesson["id"] for lesson in lessons
    ]


def test_lab_check_runs_every_lesson_of_the_perf_lab_with_the_right_prediction(labs):
    lessons = json.loads((PERF / "lessons.json").read_text())["lessons"]
    lessons.sort(key=lambda lesson: lesson["order"])
    # lab-check runs each lesson and finds its run in Krönika. The last
    # lesson runs nothing, so lab-check has no run of it to find: the proof
    # of the performance lab checks the Art. 9 row it reads.
    read = [lesson["id"] for lesson in lessons if lesson.get("kind") == "read"]
    assert read == ["art9"]
    lessons = [lesson for lesson in lessons if lesson.get("kind") != "read"]
    right = [
        (lesson["id"], lesson["predict"]["choices"].index(lesson["predict"]["answer"]))
        for lesson in lessons
    ]
    perf = labs.lab("perf")
    assert [(lesson.lesson, lesson.choice) for lesson in perf.check] == right
    assert [lesson for lesson, _ in right] == [
        "baseline",
        "tail",
        "soak",
        "saturation",
        "fault",
        "regression",
        "slo",
    ]
    for lesson in lessons:
        text = (PERF / lesson["experiment"]).read_text()
        assert "  environment: lab\n" in text, lesson["id"]


def test_lab_check_runs_lessons_of_the_tour_that_run_an_experiment(labs):
    tour = labs.lab("tour")
    assert [(check.lesson, check.experiment) for check in tour.check] == [
        ("first-run", "postgres"),
        ("guardrail", "guard-halt"),
        ("slo-to-dora", "jobs-slo"),
    ]
    for check in tour.check:
        lesson = next(item for item in TOUR_LESSONS if item.id == check.lesson)
        assert lesson.steps, check
        assert lesson.experiment(check.experiment) is not None, check


def test_the_runs_of_each_lab_land_in_the_environment_of_its_row(labs):
    lessons = json.loads((CHAOS / "lessons.json").read_text())["lessons"]
    for lesson in lessons:
        text = (CHAOS / lesson["experiment"]).read_text()
        assert "  environment: lab\n" in text, lesson["id"]
    for check in labs.lab("tour").check:
        lesson = next(item for item in TOUR_LESSONS if item.id == check.lesson)
        experiment = lesson.experiment(check.experiment)
        text = (REPO / in_repo(experiment.path)).read_text()
        assert "  environment: demo\n" in text, check
