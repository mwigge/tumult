"""The lab table: one row per lab of the demo stack, read by Make, the labs
shell and make lab-check."""

import ast
import json
import sys
from pathlib import Path

import pytest

from labkit import table
from labkit.table import Lesson, ResetCall, TableError, load_table

CHAOS = {
    "id": "chaos",
    "path": "chaos",
    "kind": "kit",
    "environment": "lab",
    "services": ["chaos-setup", "chaos-target"],
    "volumes": ["chaos-data"],
    "reset": [
        {
            "service": "chaos-target",
            "base": "LAB_TARGET_URL",
            "path": "/reset",
            "method": "POST",
            "auth": "control",
        }
    ],
    "check": [{"lesson": "latency"}, {"lesson": "db-timeout"}],
}
TOUR = {
    "id": "tour",
    "path": "tour",
    "kind": "tour",
    "environment": "demo",
    "services": ["demo-app", "demo-postgres"],
    "volumes": [],
    "reset": [],
    "check": [{"lesson": "first-run", "experiment": "postgres"}],
}
PERF = {
    "id": "perf",
    "path": "perf",
    "kind": "predict",
    "environment": "lab",
    "services": ["shop"],
    "volumes": [],
    "reset": [],
    "check": [{"lesson": "baseline", "choice": 1}, {"lesson": "tail", "choice": 0}],
}
DR = {
    "id": "dr",
    "path": "dr",
    "kind": "predict",
    "environment": "lab",
    "services": ["dr-setup", "lab-pg-primary"],
    "volumes": ["dr-primary-data"],
    "reset": [],
    "check": [{"lesson": "failover", "choice": 2}],
}
# A lab that owns no service: its lessons use the targets of the
# performance lab and of the DR lab, and its Reset puts them back.
RESILIENCE = {
    "id": "resilience",
    "path": "resilience",
    "kind": "predict",
    "environment": "lab",
    "services": [],
    "uses": ["perf", "dr"],
    "volumes": [],
    "reset": [
        {
            "service": "lab-pg-primary",
            "base": "LAB_PG_PRIMARY_URL",
            "path": "/start",
            "auth": "control",
        },
        {
            "service": "shop",
            "base": "LAB_SHOP_URL",
            "path": "/admin/build",
            "auth": "control",
            "body": {"build": "1.0.0"},
        },
    ],
    "check": [{"lesson": "payday-failover", "choice": 1}],
}


def write(tmp_path: Path, labs: list[dict], **extra) -> Path:
    path = tmp_path / "labs.json"
    path.write_text(json.dumps({"format": table.FORMAT, "labs": labs, **extra}))
    return path


def broken(tmp_path: Path, labs: list[dict], **extra) -> str:
    """The message of the error a broken table gives."""
    with pytest.raises(TableError) as error:
        load_table(write(tmp_path, labs, **extra))
    return str(error.value)


def lab(**changes) -> dict:
    return {**CHAOS, **changes}


def test_the_table_reads_each_lab_with_its_services_volumes_and_resets(tmp_path):
    labs = load_table(write(tmp_path, [TOUR, CHAOS]))
    assert labs.ids == ("tour", "chaos")
    chaos = labs.lab("chaos")
    assert (chaos.path, chaos.kind, chaos.environment) == ("chaos", "kit", "lab")
    assert chaos.services == ("chaos-setup", "chaos-target")
    assert chaos.volumes == ("chaos-data",)
    assert chaos.reset == (
        ResetCall("chaos-target", "LAB_TARGET_URL", "/reset", "POST", "control"),
    )
    assert chaos.check == (Lesson("latency"), Lesson("db-timeout"))
    tour = labs.lab("tour")
    assert tour.reset == ()
    assert tour.check == (Lesson("first-run", "postgres"),)


def test_a_reset_call_names_no_method_or_token_unless_it_needs_one(tmp_path):
    call = {"service": "chaos-target", "base": "LAB_TARGET_URL", "path": "/reset"}
    labs = load_table(write(tmp_path, [lab(reset=[call])]))
    assert labs.lab("chaos").reset == (
        ResetCall("chaos-target", "LAB_TARGET_URL", "/reset", "POST", "none"),
    )
    [read] = labs.lab("chaos").reset
    assert (read.body, read.timeout_s) == ({}, 5)


def test_a_reset_call_may_send_a_body_and_wait_longer_than_5_seconds(tmp_path):
    stop = {
        "service": "chaos-target",
        "base": "LAB_TARGET_URL",
        "path": "/stop",
        "auth": "control",
        "body": {"mode": "fast"},
        "timeout_s": 60,
    }
    [call] = load_table(write(tmp_path, [lab(reset=[stop])])).lab("chaos").reset
    assert call == ResetCall(
        "chaos-target",
        "LAB_TARGET_URL",
        "/stop",
        "POST",
        "control",
        body={"mode": "fast"},
        timeout_s=60,
    )


@pytest.mark.parametrize("timeout", [0, 301, 1.5, True, "60"])
def test_a_reset_call_with_a_body_that_is_no_object_or_a_wrong_wait_is_named(
    tmp_path, timeout
):
    call = {
        "service": "chaos-target",
        "base": "LAB_TARGET_URL",
        "path": "/reset",
        "body": ["fast"],
        "timeout_s": timeout,
    }
    lines = broken(tmp_path, [lab(reset=[call])]).splitlines()
    assert "- labs[0].reset[0].body: must be a JSON object, such as {}" in lines
    assert "- labs[0].reset[0].timeout_s: must be whole seconds from 1 to 300" in lines


def test_an_unknown_lab_names_the_labs_of_the_table(tmp_path):
    labs = load_table(write(tmp_path, [TOUR, CHAOS]))
    with pytest.raises(LookupError) as error:
        labs.lab("dr")
    assert str(error.value) == "There is no lab 'dr'. The labs: tour, chaos."


def test_a_table_of_another_format_or_with_no_lab_is_refused(tmp_path):
    message = broken(tmp_path, [], format="tumult-lab-table/v0")
    assert f"- format: must be {table.FORMAT}" in message
    assert "- labs: must name one lab at least" in message


def test_a_broken_table_names_the_file_and_each_broken_field(tmp_path):
    message = broken(
        tmp_path,
        [
            lab(
                id="Chaos",
                path="api",
                kind="robot",
                environment="",
                services=[],
                volumes=["Bad Volume"],
                colour="red",
            )
        ],
    )
    assert message.startswith(f"The lab table {tmp_path / 'labs.json'} is broken:\n")
    for line in (
        "- labs[0]: unknown field colour",
        "- labs[0].id: must be a lower case name, such as chaos",
        "- labs[0].path: must be a lower case name that is not api or kit",
        "- labs[0].kind: must be one of kit, tour, predict",
        "- labs[0].environment: must be a lower case name, such as lab",
        "- labs[0].services: must name one service at least",
        "- labs[0].volumes[0]: must be a compose name, such as lab-data",
    ):
        assert line in message.splitlines()


def test_two_labs_never_share_an_id_a_path_a_service_or_a_volume(tmp_path):
    other = lab(services=["chaos-target", "dr-orders"])
    message = broken(tmp_path, [CHAOS, other])
    for line in (
        "- labs[1].id: chaos is the id of another lab",
        "- labs[1].path: chaos is the path of another lab",
        "- labs[1].services: chaos-target is a service of another lab",
        "- labs[1].volumes: chaos-data is a volume of another lab",
    ):
        assert line in message.splitlines()


def test_a_reset_call_goes_to_a_service_of_its_lab_with_a_known_token(tmp_path):
    call = {
        "service": "demo-app",
        "base": "TARGET",
        "path": "reset",
        "method": "DELETE",
        "auth": "admin",
        "headers": {},
    }
    message = broken(tmp_path, [lab(reset=[call])])
    for line in (
        "- labs[0].reset[0]: unknown field headers",
        "- labs[0].reset[0].service: demo-app is not a service of this lab",
        "- labs[0].reset[0].base: must be a setting of the shell such as LAB_TARGET_URL",
        "- labs[0].reset[0].path: must start with /",
        "- labs[0].reset[0].method: must be one of POST, GET",
        "- labs[0].reset[0].auth: must be one of control, none",
    ):
        assert line in message.splitlines()


def test_a_lab_may_own_no_service_and_use_the_targets_of_other_labs(tmp_path):
    labs = load_table(write(tmp_path, [RESILIENCE, PERF, DR]))
    resilience = labs.lab("resilience")
    assert (resilience.services, resilience.volumes) == ((), ())
    assert resilience.uses == ("perf", "dr")
    # Its Reset puts back the targets of the labs it uses.
    assert [call.service for call in resilience.reset] == ["lab-pg-primary", "shop"]
    assert labs.lab("perf").uses == ()


def test_a_lab_reaches_its_own_services_and_volumes_and_those_of_the_labs_it_uses(
    tmp_path,
):
    labs = load_table(write(tmp_path, [CHAOS, PERF, DR, RESILIENCE]))
    resilience = labs.reach("resilience")
    assert resilience.id == "resilience"
    assert resilience.services == ("shop", "dr-setup", "lab-pg-primary")
    assert resilience.volumes == ("dr-primary-data",)
    # A lab that uses no other lab reaches what it owns.
    assert labs.reach("chaos") == labs.lab("chaos")
    with pytest.raises(LookupError):
        labs.reach("gameday")


def test_a_lab_uses_other_labs_of_the_table_each_once(tmp_path):
    uses = ["perf", "perf", "resilience", "gameday", 5]
    lines = broken(tmp_path, [PERF, DR, {**RESILIENCE, "uses": uses}]).splitlines()
    for line in (
        "- labs[2].uses[1]: perf is already named above",
        "- labs[2].uses[2]: a lab cannot use itself",
        "- labs[2].uses[3]: there is no lab gameday in the table",
        "- labs[2].uses[4]: must be a lower case name, such as dr",
    ):
        assert line in lines
    message = broken(tmp_path, [PERF, DR, {**RESILIENCE, "uses": "perf"}])
    assert "- labs[2].uses: must be a list" in message.splitlines()


def test_a_lab_with_no_service_uses_another_lab(tmp_path):
    message = broken(tmp_path, [PERF, {**RESILIENCE, "uses": [], "reset": []}])
    assert "- labs[1].services: must name one service at least" in message.splitlines()


def test_a_reset_call_goes_to_a_lab_it_uses_and_to_no_other(tmp_path):
    only_dr = {**RESILIENCE, "uses": ["dr"]}
    message = broken(tmp_path, [CHAOS, PERF, DR, only_dr])
    assert (
        "- labs[3].reset[1].service: shop is not a service of this lab or of a "
        "lab it uses"
    ) in message.splitlines()


def test_a_tour_lesson_picks_an_experiment_and_a_kit_lesson_does_not(tmp_path):
    tour = {**TOUR, "check": [{"lesson": "first-run"}]}
    chaos = lab(check=[{"lesson": "latency", "experiment": "postgres"}, {}])
    message = broken(tmp_path, [tour, chaos])
    for line in (
        "- labs[0].check[0].experiment: a lesson of the tour picks an experiment",
        "- labs[1].check[0].experiment: only a lesson of the tour picks an experiment",
        "- labs[1].check[1].lesson: must be a lower case name, such as latency",
    ):
        assert line in message.splitlines()


def test_a_predict_lab_reads_the_choice_of_each_lesson(tmp_path):
    perf = load_table(write(tmp_path, [PERF])).lab("perf")
    assert perf.kind == "predict"
    assert perf.check == (Lesson("baseline", choice=1), Lesson("tail", choice=0))


def test_a_predict_lesson_names_its_choice_and_no_other_lesson_does(tmp_path):
    perf = {
        **PERF,
        "check": [
            {"lesson": "baseline"},
            {"lesson": "tail", "choice": -1},
            {"lesson": "soak", "choice": "1"},
            {"lesson": "saturation", "choice": True},
            {"lesson": "fault", "choice": 1, "experiment": "fault"},
        ],
    }
    tour = {**TOUR, "check": [{**TOUR["check"][0], "choice": 0}]}
    chaos = lab(check=[{"lesson": "latency", "choice": 2}])
    lines = broken(tmp_path, [perf, tour, chaos]).splitlines()
    for index in range(4):
        assert (
            f"- labs[0].check[{index}].choice: a lesson of a predict lab names its "
            "choice: the place of the answer, from 0"
        ) in lines
    for line in (
        "- labs[0].check[4].experiment: only a lesson of the tour picks an experiment",
        "- labs[1].check[0].choice: only a lesson of a predict lab names a choice",
        "- labs[2].check[0].choice: only a lesson of a predict lab names a choice",
    ):
        assert line in lines
    assert not any(line.startswith("- labs[0].check[4].choice") for line in lines)


def test_a_field_of_the_wrong_type_is_named_and_not_read_further(tmp_path):
    message = broken(tmp_path, [lab(services="chaos-target", reset={}, check=None)])
    for line in (
        "- labs[0].services: must be a list",
        "- labs[0].reset: must be a list",
        "- labs[0].check: must be a list",
    ):
        assert line in message.splitlines()
    assert broken(tmp_path, ["chaos"]).endswith("- labs[0]: must be an object")
    message = broken(tmp_path, [lab(reset=["chaos-target"], check=["latency"])])
    assert "- labs[0].reset[0]: must be an object" in message.splitlines()
    assert "- labs[0].check[0]: must be an object" in message.splitlines()


def test_a_table_that_is_not_an_object_is_refused(tmp_path):
    path = tmp_path / "labs.json"
    path.write_text(json.dumps([CHAOS]))
    with pytest.raises(TableError) as error:
        load_table(path)
    assert str(error.value).endswith("is broken:\n- table: must be an object")


def test_a_table_that_is_not_json_names_the_file(tmp_path):
    path = tmp_path / "labs.json"
    path.write_text("{")
    with pytest.raises(TableError) as error:
        load_table(path)
    assert str(error.value).startswith(f"The lab table {path} is not JSON: ")
    with pytest.raises(TableError) as error:
        load_table(tmp_path / "missing.json")
    assert str(error.value).startswith(
        f"The lab table {tmp_path / 'missing.json'} cannot be read: "
    )


def test_the_table_reader_needs_the_standard_library_alone():
    # make lab-reset and make lab-check read the table on the host, where
    # the packages of the labs image are not installed.
    tree = ast.parse(Path(table.__file__).read_text())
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
    assert imported <= set(sys.stdlib_module_names) | {"__future__"}
