"""The pinned tools of the labs image: each file is checked before it is written."""

import hashlib
import re
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import pytest

from install_tools import PINS, Pin, architecture, fetch, install, install_all

REPO = Path(__file__).resolve().parents[3]

# The digests checked by download against the GitHub and PGDG releases.
CHECKED = {
    (
        "oha",
        "amd64",
    ): "620bb9e16fb53eabc9a3fc45f88bdb41fefa3fee5c05e75892011ce320391716",
    (
        "oha",
        "arm64",
    ): "99a790eb8c3e0feaca974bd6b32f0f8d4426a0c5b289f39e833e5b2c7529cd39",
    (
        "postgresql-client-16",
        "amd64",
    ): "67f09aad40784836121a9d5ddf21d3153bd62104b209176db01924015b2510b9",
    (
        "postgresql-client-16",
        "arm64",
    ): "b3d12bb3964655a659bbce7431bb7a79c9fa1fb367edd3da4c45d89659759957",
}


def test_every_tool_has_a_checked_pin_for_both_arches():
    assert {(tool, arch) for tool in PINS for arch in PINS[tool]} == set(CHECKED)
    for (tool, arch), digest in CHECKED.items():
        assert PINS[tool][arch].sha256 == digest, (tool, arch)


def test_oha_is_version_1_16_0_from_its_github_release():
    for arch in ("amd64", "arm64"):
        pin = PINS["oha"][arch]
        assert pin.url == (
            f"https://github.com/hatoo/oha/releases/download/v1.16.0/oha-linux-{arch}"
        )
        assert pin.name == "oha"
        assert pin.mode == 0o755


def test_oha_is_the_one_the_examples_proof_checks():
    workflow = (REPO / ".github/workflows/examples-proof.yml").read_text()
    assert "  OHA_VERSION: v1.16.0\n" in workflow
    assert f"  OHA_SHA256: {PINS['oha']['amd64'].sha256}\n" in workflow


def test_the_psql_client_is_16_for_the_debian_of_the_base_from_the_pgdg_archive():
    for arch in ("amd64", "arm64"):
        pin = PINS["postgresql-client-16"][arch]
        name = f"postgresql-client-16_16.16-1.pgdg13+1_{arch}.deb"
        assert pin.name == name
        # apt-archive keeps every version; the live pool drops old ones.
        assert pin.url == (
            "https://apt-archive.postgresql.org/pub/repos/apt/pool/main/p/"
            "postgresql-16/" + name.replace("+", "%2B")
        )
        assert pin.mode == 0o644


def test_every_pin_is_a_sha256_of_a_fixed_https_file():
    for tool, arches in PINS.items():
        for arch, pin in arches.items():
            assert re.fullmatch(r"[0-9a-f]{64}", pin.sha256), (tool, arch)
            assert pin.url.startswith("https://"), (tool, arch)
            assert "/" not in pin.name and pin.name, (tool, arch)


@pytest.mark.parametrize(
    "machine,arch", [("x86_64", "amd64"), ("amd64", "amd64"), ("aarch64", "arm64")]
)
def test_the_machine_names_the_arch_of_the_pins(machine, arch):
    assert architecture(machine) == arch


def test_another_machine_is_refused():
    with pytest.raises(RuntimeError, match="amd64 and arm64"):
        architecture("riscv64")


def pin_of(payload: bytes, name="tool", mode=0o755) -> Pin:
    return Pin(
        "https://example.invalid/" + name,
        hashlib.sha256(payload).hexdigest(),
        name,
        mode,
    )


def test_a_file_with_its_checksum_is_written_with_its_mode(tmp_path):
    written = install(pin_of(b"the tool"), tmp_path, lambda _url: b"the tool")
    assert written == tmp_path / "tool"
    assert written.read_bytes() == b"the tool"
    assert written.stat().st_mode & 0o777 == 0o755


def test_a_file_with_another_checksum_is_never_written(tmp_path):
    with pytest.raises(RuntimeError, match="checksum"):
        install(pin_of(b"the tool"), tmp_path, lambda _url: b"something else")
    assert list(tmp_path.iterdir()) == []


def test_install_all_takes_the_pins_of_the_arch_of_the_machine(tmp_path):
    payloads = {"oha": b"oha binary", "client": b"client package"}
    pins = {
        "oha": {
            "amd64": pin_of(b"wrong arch", "oha"),
            "arm64": pin_of(payloads["oha"], "oha"),
        },
        "client": {
            "amd64": pin_of(b"wrong arch", "client.deb", 0o644),
            "arm64": pin_of(payloads["client"], "client.deb", 0o644),
        },
    }
    asked = []

    def fake_fetch(url):
        asked.append(url)
        return payloads[url.rsplit("/", 1)[1].removesuffix(".deb")]

    install_all("aarch64", tmp_path / "bin", tmp_path / "debs", fake_fetch, pins)
    assert asked == [pins["oha"]["arm64"].url, pins["client"]["arm64"].url]
    assert (tmp_path / "bin" / "oha").read_bytes() == b"oha binary"
    assert (tmp_path / "debs" / "client.deb").read_bytes() == b"client package"


class Body(BaseHTTPRequestHandler):
    body = b""

    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Length", str(len(self.body)))
        self.end_headers()
        self.wfile.write(self.body)

    def log_message(self, *_args):
        return


@pytest.fixture
def server():
    httpd = ThreadingHTTPServer(("127.0.0.1", 0), Body)
    thread = threading.Thread(target=httpd.serve_forever, daemon=True)
    thread.start()
    yield f"http://127.0.0.1:{httpd.server_address[1]}/file"
    httpd.shutdown()
    httpd.server_close()


def test_fetch_reads_the_whole_file(server):
    Body.body = b"x" * 1000
    assert fetch(server, limit=1000) == b"x" * 1000


def test_fetch_refuses_a_file_over_its_limit(server):
    Body.body = b"x" * 1001
    with pytest.raises(RuntimeError, match="larger than"):
        fetch(server, limit=1000)
