"""docker/docker-compose.labs.yml: the labs shell and the chaos target in the
one demo stack."""

from pathlib import Path

import pytest

import lab_setup
from labkit.testing import hardening_problems, load_compose, published_ports

REPO = Path(__file__).resolve().parents[3]
LABS = REPO / "docker/docker-compose.labs.yml"
STACK = [
    REPO / "docker/docker-compose.demo.yml",
    REPO / "docker/docker-compose.kronika.yml",
]
MIB = {"M": 1, "G": 1024}


@pytest.fixture(scope="module")
def compose():
    """The services of the labs. What the file adds to tumultd of
    docker-compose.kronika.yml is not one of them: see `added`. Nor is the
    proxy that tumultd reaches Docker through, with its network."""
    found = load_compose(LABS)
    del found["services"]["tumultd"]
    del found["services"]["docker-proxy"]
    del found["networks"]["docker-calls"]
    return found


@pytest.fixture(scope="module")
def added():
    """What the labs file adds to tumultd, which runs the demo experiments."""
    return load_compose(LABS)["services"]["tumultd"]


def mib(value: str) -> int:
    return int(value[:-1]) * MIB[value[-1]]


def test_the_labs_are_part_of_the_one_demo_project(compose):
    assert compose["name"] == "tumult-demo"
    assert set(compose["services"]) == {
        "labs",
        "chaos-target",
        "chaos-setup",
        "lab-setup",
        "shop",
        "dr-setup",
        "lab-pg-primary",
        "lab-pg-standby",
        "dr-orders",
    }


def test_every_lab_service_has_a_name_no_other_file_of_the_stack_has(compose):
    # Compose merges services of the same name across the files of a project.
    others = {name for path in STACK for name in load_compose(path)["services"]}
    assert not set(compose["services"]) & others


def test_only_the_shell_is_published_and_only_on_loopback_8088(compose):
    # LABS_PORT of .env moves it; 8088 without it.
    assert published_ports(compose) == ["127.0.0.1:${LABS_PORT:-8088}:8000"]
    assert compose["services"]["labs"]["ports"] == ["127.0.0.1:${LABS_PORT:-8088}:8000"]


def test_no_lab_service_mounts_the_docker_socket(compose):
    for name, service in compose["services"].items():
        for volume in service.get("volumes", []):
            assert "docker" not in str(volume), name


def test_tumultd_gets_the_proxy_the_key_and_the_policy_and_no_token(added):
    # scripts/test-container-images.py holds what each of them is for.
    assert set(added) == {
        "command",
        "volumes",
        "networks",
        "depends_on",
        "environment",
        "deploy",
    }
    # The script writes the connectors file, then becomes tumultd.
    assert added["command"] == ["sh", "/signoz/with-connectors.sh", "tumultd"]
    assert set(added["environment"]) == {
        "DOCKER_HOST",
        "TUMULT_TOOL_POLICY",
        "TUMULT_FILES_DIR",
        # The secret that demo-postgres.toon names. tumultd reads it for a
        # run, as the demo policy lists the name.
        "DEMO_POSTGRES_PASSWORD",
        # What the script asks: which tools run, and the ports of the links.
        "SIGNOZ",
        "SIGNOZ_PORT",
        "COMPOSE_PROFILES",
        "KRONIKA_HOST_HTTP_PORT",
    }
    # The memory of docker-compose.kronika.yml stays: the budget of the
    # README counts it once.
    assert added["deploy"]["resources"]["limits"] == {"cpus": "4"}


def test_every_lab_service_keeps_the_chaos_lab_hardening(compose):
    # The one-shot setups run as root to give their files to user 10001.
    setups = ("chaos-setup", "lab-setup", "dr-setup")
    assert hardening_problems(compose, setup=setups) == []
    for name in setups:
        assert compose["services"][name]["read_only"] is True, name


def test_every_lab_service_has_limits_of_memory_cpu_and_processes(compose):
    limits = {}
    for name, service in compose["services"].items():
        resources = service["deploy"]["resources"]["limits"]
        assert float(resources["cpus"]) > 0, name
        # Compose refuses pids_limit next to deploy limits, so pids live there.
        assert "pids_limit" not in service, name
        assert int(resources["pids"]) > 0, name
        limits[name] = mib(resources["memory"])
    assert limits == {
        "labs": 768,
        "chaos-target": 128,
        "chaos-setup": 64,
        "lab-setup": 64,
        "shop": 128,
        "dr-setup": 64,
        # Postgres takes 128 MB of shared buffers, so each server gets more.
        "lab-pg-primary": 384,
        "lab-pg-standby": 384,
        "dr-orders": 128,
    }


def test_the_stack_stays_on_its_one_network(compose):
    assert not compose["networks"]
    for name, service in compose["services"].items():
        assert "networks" not in service, name
    assert compose["services"]["chaos-setup"]["network_mode"] == "none"
    assert compose["services"]["dr-setup"]["network_mode"] == "none"
    # lab-setup asks tumultd, on the network of the stack.
    assert "network_mode" not in compose["services"]["lab-setup"]


def test_lab_setup_makes_the_lab_users_once_krönika_is_healthy(compose):
    setup = compose["services"]["lab-setup"]
    assert setup["command"] == ["python", "/lab_setup.py"]
    assert "../labs/engine/lab_setup.py:/lab_setup.py:ro" in setup["volumes"]
    assert "lab-daemon:/lab-daemon" in setup["volumes"]
    assert setup["environment"] == {
        "KRONIKA_URL": "http://tumultd:4318",
        "KRONIKA_ADMIN_TOKEN": "${KRONIKA_BOOTSTRAP_TOKEN:?required - run make demo, which writes .env}",
        "LAB_TOKEN_DIR": "/lab-daemon",
        # The one password of every person of a new demo.
        "DEMO_PASSWORD": "${DEMO_PASSWORD:-admin}",
        # The experiment it registers, so an alert leads to a test at once.
        "DEMO_EXPERIMENT_FILE": "/demo-experiments/demo-postgres.toon",
        "LAB_SLO_DIR": "/lab-slos",
        # The made-up traffic of the lab SLOs goes to the OTLP route.
        "KRONIKA_INGEST_TOKEN": "${KRONIKA_INGEST_TOKEN:?required - run make demo, which writes .env}",
    }
    assert setup["depends_on"] == {"tumultd": {"condition": "service_healthy"}}
    assert setup["restart"] == "no"


def test_lab_setup_reads_the_one_slo_file_of_each_lab_target(compose):
    # Each file is mounted alone and read only, under the name setup reads.
    mounted = {
        volume.split(":")[1]: volume.split(":")[0]
        for volume in compose["services"]["lab-setup"]["volumes"]
        if ":/lab-slos/" in volume
    }
    assert mounted == {
        "/lab-slos/checkout.slo.yaml": "../perf-lab/perflab/slos/checkout.slo.yaml",
        "/lab-slos/orders.slo.yaml": "../dr-lab/drlab/slos/orders.slo.yaml",
        "/lab-slos/teaching-api.slo.yaml": "../chaos-lab/agent/slos/teaching-api.slo.yaml",
    }
    for volume in compose["services"]["lab-setup"]["volumes"]:
        if ":/lab-slos/" in volume:
            assert volume.endswith(":ro"), volume
    root = Path(__file__).resolve().parents[3] / "docker"
    for source in mounted.values():
        assert (root / source).resolve().is_file(), source


def test_the_shell_sends_lab_runs_to_krönika_with_the_token_of_lab_runner(compose):
    labs = compose["services"]["labs"]
    environment = labs["environment"]
    assert environment["LAB_DAEMON_URL"] == "http://tumultd:4318"
    assert environment["LAB_DAEMON_TOKEN_FILE"] == "/lab-daemon/lab-runner.token"
    # The drill of the DR lab enters its record as learner; no token of
    # reviewer reaches the shell.
    assert environment["LAB_LEARNER_TOKEN_FILE"] == "/lab-daemon/learner.token"
    assert "reviewer" not in str(environment).lower()
    assert environment["LAB_KRONIKA_URL"] == (
        "http://localhost:${KRONIKA_HOST_HTTP_PORT:-14318}"
    )
    assert environment["LAB_OTLP_ENDPOINT"] == "http://tumult-collector:4317"
    # The settings of the lab, not of a Tumult CLI in the container.
    assert "TUMULT_DAEMON_URL" not in environment
    assert "lab-daemon:/lab-daemon:ro" in labs["volumes"]
    assert labs["depends_on"]["lab-setup"] == {
        "condition": "service_completed_successfully"
    }
    # The shell never holds the bootstrap token of admin, and the token of
    # the labs is on a volume no other lab service mounts.
    assert "KRONIKA_BOOTSTRAP_TOKEN" not in str(labs)
    assert "KRONIKA_INGEST_TOKEN" not in str(labs)
    for name in set(compose["services"]) - {"labs", "lab-setup"}:
        assert "lab-daemon" not in str(compose["services"][name]), name
    assert "lab-daemon" in compose["volumes"]


def test_the_tour_calls_tumult_mcp_of_the_stack_as_the_user_demo_tour(compose):
    labs = compose["services"]["labs"]
    environment = labs["environment"]
    assert environment["LAB_MCP_URL"] == "http://tumult-mcp:3100"
    # The token is a file of the volume that only labs reads, never a value
    # of the environment, which docker inspect shows.
    folder = "/lab-daemon"
    assert environment["LAB_MCP_TOKEN_FILE"] == f"{folder}/{lab_setup.TOUR_TOKEN_NAME}"
    assert f"lab-daemon:{folder}:ro" in labs["volumes"]
    assert compose["services"]["lab-setup"]["environment"]["LAB_TOKEN_DIR"] == folder
    # lab-setup has written it before the shell starts.
    assert labs["depends_on"]["lab-setup"] == {
        "condition": "service_completed_successfully"
    }
    # The labs shell starts and serves the other labs while tumult-mcp starts.
    assert "tumult-mcp" not in labs["depends_on"]


def test_tumult_mcp_asks_the_daemon_of_lab_setup_who_a_token_names(compose):
    demo = load_compose(STACK[0])["services"]["tumult-mcp"]
    setup = compose["services"]["lab-setup"]["environment"]
    assert demo["environment"]["TUMULT_DAEMON_URL"] == setup["KRONIKA_URL"]
    # The network of the stack is plain HTTP.
    assert demo["environment"]["TUMULT_DAEMON_INSECURE"] == "1"


def test_no_service_of_the_stack_has_a_shared_token_of_tumult_mcp(compose):
    for path in [LABS, *STACK]:
        assert "TUMULT_MCP_TOKEN" not in path.read_text(), path.name


def test_the_shell_is_the_labs_image_built_from_the_workspace(compose):
    build = compose["services"]["labs"]["build"]
    assert build["context"] == ".."
    assert build["dockerfile"] == "labs/engine/Dockerfile"
    assert build["additional_contexts"] == {
        "kit": "../labs/kit",
        "chaos": "../chaos-lab",
        "perf": "../perf-lab",
        "dr": "../dr-lab",
        "resilience": "../resilience-lab",
    }


def test_the_shell_reaches_the_chaos_target_with_the_token_of_the_setup(compose):
    labs = compose["services"]["labs"]
    target = compose["services"]["chaos-target"]
    assert labs["environment"]["LAB_TARGET_URL"] == "http://chaos-target:5000"
    assert labs["environment"]["LAB_DATA_DIR"] == "/data/chaos"
    assert labs["environment"]["LAB_CONTROL_TOKEN_FILE"] == "/control/token"
    assert target["environment"]["LAB_CONTROL_TOKEN_FILE"] == "/control/token"
    assert "lab-control:/control:ro" in labs["volumes"]
    assert "lab-control:/control:ro" in target["volumes"]
    assert "lab-control:/control" in compose["services"]["chaos-setup"]["volumes"]
    assert "ports" not in target
    # The same teaching API as the standalone chaos lab.
    assert target["build"] == "../chaos-lab/targets/api"
    assert labs["depends_on"] == {
        "chaos-setup": {"condition": "service_completed_successfully"},
        "chaos-target": {"condition": "service_healthy"},
        "lab-setup": {"condition": "service_completed_successfully"},
        "dr-setup": {"condition": "service_completed_successfully"},
    }


def test_the_shop_of_the_perf_lab_is_built_from_its_folder_with_no_host_port(
    compose,
):
    shop = compose["services"]["shop"]
    assert shop["build"] == "../perf-lab/targets/shop"
    assert "ports" not in shop
    # The shop alone: the resilience lab turns on its downstream mode, a call
    # to the orders app of the DR lab for each checkout, or picks the teaching
    # API of the chaos lab as its payment provider, for its runs.
    assert shop["environment"] == {
        "LAB_CONTROL_TOKEN_FILE": "/control/token",
        "SHOP_DOWNSTREAM_URL": "http://dr-orders:8080/health",
        "SHOP_DOWNSTREAM_MODE": "off",
        "SHOP_PAYMENT_URL": "http://chaos-target:5000/work",
    }
    assert shop["volumes"] == ["lab-control:/control:ro"]
    assert shop["depends_on"] == {
        "chaos-setup": {"condition": "service_completed_successfully"}
    }
    test = " ".join(shop["healthcheck"]["test"])
    assert "http://127.0.0.1:5000/health" in test
    assert shop["restart"] == "unless-stopped"


def test_the_shell_reaches_the_shop_with_the_control_token_of_the_setup(compose):
    labs = compose["services"]["labs"]
    assert labs["environment"]["LAB_SHOP_URL"] == "http://shop:5000"
    assert labs["environment"]["LAB_PERF_DATA_DIR"] == "/data/perf"
    # The shell serves the other labs while the shop starts.
    assert "shop" not in labs["depends_on"]


def test_the_shell_reports_healthy_on_its_open_health_check(compose):
    test = " ".join(compose["services"]["labs"]["healthcheck"]["test"])
    assert "http://127.0.0.1:8000/api/health" in test


def mounts_of(compose, volume: str) -> dict[str, list[str]]:
    """Each service that mounts the named volume, with its mounts of it."""
    found: dict[str, list[str]] = {}
    for name, service in compose["services"].items():
        for item in service.get("volumes", []):
            if str(item).split(":", 1)[0] == volume:
                found.setdefault(name, []).append(item)
    return found


def test_the_dr_pair_is_the_lab_postgres_image_in_its_two_roles(compose):
    primary = compose["services"]["lab-pg-primary"]
    standby = compose["services"]["lab-pg-standby"]
    for name, server in (("primary", primary), ("standby", standby)):
        assert server["build"] == "../dr-lab/targets/postgres", name
        assert server["environment"]["LAB_PG_ROLE"] == name
        # The control program takes the token every lab target takes.
        assert server["environment"]["LAB_CONTROL_TOKEN_FILE"] == "/control/token"
        assert "lab-control:/control:ro" in server["volumes"], name
        assert f"dr-{name}-data:/var/lib/postgresql/data" in server["volumes"]
        # Postgres writes its socket and lock files there; the root is read-only.
        assert any(item.startswith("/var/run/postgresql:") for item in server["tmpfs"])
        # A crash stop kills every server process, and the init reaps them.
        assert server["init"] is True, name
        assert server["stop_grace_period"] == "30s", name
        assert "ports" not in server, name
        assert server["restart"] == "unless-stopped", name
        assert server["depends_on"]["chaos-setup"] == {
            "condition": "service_completed_successfully"
        }
    assert primary["environment"] == {
        "LAB_PG_ROLE": "primary",
        "LAB_CONTROL_TOKEN_FILE": "/control/token",
        "POSTGRES_PASSWORD_FILE": "/secrets/postgres-password",
        "LAB_PG_REPLICATION_PASSWORD_FILE": "/secrets/replication-password",
        "LAB_PG_APP_PASSWORD_FILE": "/secrets/app-password",
    }
    assert standby["environment"] == {
        "LAB_PG_ROLE": "standby",
        "LAB_PG_PRIMARY_HOST": "lab-pg-primary",
        "LAB_CONTROL_TOKEN_FILE": "/control/token",
        "LAB_PG_REPLICATION_PASSWORD_FILE": "/secrets/replication-password",
    }
    # The standby copies the primary once the primary takes connections.
    assert standby["depends_on"]["lab-pg-primary"] == {"condition": "service_healthy"}
    assert primary["depends_on"]["dr-setup"] == {
        "condition": "service_completed_successfully"
    }


def test_the_orders_app_writes_to_the_server_of_the_pair_that_takes_writes(compose):
    orders = compose["services"]["dr-orders"]
    assert orders["build"] == "../dr-lab/targets/orders"
    assert orders["environment"] == {
        "ORDERS_DB_HOSTS": "lab-pg-primary:5432,lab-pg-standby:5432",
        "ORDERS_DB_PASSWORD_FILE": "/secrets/app-password",
    }
    assert orders["volumes"] == ["dr-secrets:/secrets:ro"]
    assert "ports" not in orders
    test = " ".join(orders["healthcheck"]["test"])
    assert "http://127.0.0.1:8080/health" in test
    assert orders["depends_on"] == {"lab-pg-standby": {"condition": "service_healthy"}}


def test_the_passwords_of_the_pair_are_on_a_volume_of_the_dr_lab_and_the_shell(
    compose,
):
    setup = compose["services"]["dr-setup"]
    assert setup["command"] == ["python", "/setup.py"]
    assert setup["volumes"] == [
        "dr-secrets:/secrets",
        "../dr-lab/setup.py:/setup.py:ro",
    ]
    assert setup["restart"] == "no"
    assert mounts_of(compose, "dr-secrets") == {
        "dr-setup": ["dr-secrets:/secrets"],
        "labs": ["dr-secrets:/dr-secrets:ro"],
        "lab-pg-primary": ["dr-secrets:/secrets:ro"],
        "lab-pg-standby": ["dr-secrets:/secrets:ro"],
        "dr-orders": ["dr-secrets:/secrets:ro"],
    }
    # Each password of the pair is a file; none is a value of the environment.
    for name in ("labs", "lab-pg-primary", "lab-pg-standby", "dr-orders"):
        environment = compose["services"][name]["environment"]
        named = [key for key in environment if "PASSWORD" in key]
        assert named and all(key.endswith("PASSWORD_FILE") for key in named), name


def test_the_shell_reaches_the_dr_lab_with_the_superuser_password_and_the_token(
    compose,
):
    labs = compose["services"]["labs"]
    environment = labs["environment"]
    assert environment["LAB_DR_DATA_DIR"] == "/data/dr"
    assert environment["LAB_DR_ORDERS_URL"] == "http://dr-orders:8080"
    assert environment["LAB_PG_PRIMARY_URL"] == "http://lab-pg-primary:8008"
    assert environment["LAB_PG_STANDBY_URL"] == "http://lab-pg-standby:8008"
    assert environment["LAB_DR_PG_PASSWORD_FILE"] == "/dr-secrets/postgres-password"
    # The shell serves the other labs while the pair starts.
    for name in ("lab-pg-primary", "lab-pg-standby", "dr-orders"):
        assert name not in labs["depends_on"], name
    assert {"dr-secrets", "dr-primary-data", "dr-standby-data"} <= set(
        compose["volumes"]
    )


def test_the_shell_keeps_the_runs_of_the_resilience_lab_and_reaches_its_targets(
    compose,
):
    environment = compose["services"]["labs"]["environment"]
    assert environment["LAB_RESILIENCE_DATA_DIR"] == "/data/resilience"
    # The lab uses the shop, the pair, the orders app and the payment
    # provider by the settings the performance lab, the DR lab and the chaos
    # lab use.
    for name in (
        "LAB_SHOP_URL",
        "LAB_DR_ORDERS_URL",
        "LAB_PG_PRIMARY_URL",
        "LAB_PG_STANDBY_URL",
        "LAB_DR_PG_PASSWORD_FILE",
        "LAB_TARGET_URL",
    ):
        assert name in environment, name
    # The shop calls the orders app and the payment provider by their names
    # on the network of the stack.
    assert {"dr-orders", "chaos-target"} <= set(compose["services"])
