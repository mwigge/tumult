"""The live proof of downstream mode keeps the lab hardening. Its compose file
is parsed here, never started."""

import ast
from pathlib import Path
from typing import Any

import yaml

from shop import PATIENT_TIMEOUT_MS

HERE = Path(__file__).parents[1]
PROOF = HERE.parents[2] / "scripts/proof/shop-downstream"


def compose() -> dict[str, Any]:
    return yaml.safe_load((PROOF / "compose.yml").read_text(encoding="utf-8"))


def constants(path: Path) -> dict[str, object]:
    """The plain constants at the top level of a Python file."""
    tree = ast.parse(path.read_text(encoding="utf-8"))
    return {
        target.id: node.value.value
        for node in tree.body
        if isinstance(node, ast.Assign) and isinstance(node.value, ast.Constant)
        for target in node.targets
        if isinstance(target, ast.Name)
    }


def test_the_proof_runs_as_a_compose_project_of_its_own():
    assert compose()["name"] == "r311-shop"


def test_every_service_keeps_the_hardening_of_the_chaos_lab_target():
    services = compose()["services"]
    assert sorted(services) == ["downstream", "shop"]
    for name, service in services.items():
        assert service["user"] == "10001:10001", name
        assert service["read_only"] is True, name
        assert service["cap_drop"] == ["ALL"], name
        assert service["security_opt"] == ["no-new-privileges:true"], name
        assert service["mem_limit"] and service["pids_limit"], name
        assert not any("docker.sock" in mount for mount in service.get("volumes", []))


def test_every_port_is_published_on_the_loopback_interface_only():
    services = compose()["services"].values()
    ports = [port for service in services for port in service["ports"]]
    assert len(ports) == 2
    assert all(port.startswith("127.0.0.1:") for port in ports)


def test_the_shop_calls_the_stub_by_an_alias_on_the_internal_network():
    file = compose()
    shop, stub = file["services"]["shop"], file["services"]["downstream"]
    assert file["networks"]["sandbox"] == {"internal": True}
    assert "sandbox" in shop["networks"]
    assert stub["networks"]["sandbox"] == {"aliases": ["payments"]}
    assert shop["environment"]["SHOP_DOWNSTREAM_URL"] == "http://payments:5000/pay"
    assert stub["volumes"] == ["./stub.py:/stub/stub.py:ro"]
    assert stub["command"] == ["python", "/stub/stub.py"]


def test_the_shop_is_built_from_this_folder_and_the_stub_runs_on_its_base_image():
    file = compose()
    assert (PROOF / file["services"]["shop"]["build"]).resolve() == HERE.resolve()
    base = (HERE / "Dockerfile").read_text(encoding="utf-8").splitlines()[0]
    assert file["services"]["downstream"]["image"] == base.removeprefix("FROM ")


def test_the_checks_expect_the_settings_of_the_proof_and_of_the_shop():
    environment = compose()["services"]["shop"]["environment"]
    checks = constants(PROOF / "check.py")
    assert checks["DOWNSTREAM_URL"] == environment["SHOP_DOWNSTREAM_URL"]
    assert str(checks["TIMEOUT_MS"]) == environment["SHOP_DOWNSTREAM_TIMEOUT_MS"]
    assert checks["PATIENT_MS"] == PATIENT_TIMEOUT_MS
