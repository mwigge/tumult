#!/usr/bin/env python3
"""Checks of the container images and the stacks that run them.

They read the files only: the Dockerfiles, the compose files, the table of
programs (docker/image-programs.toml) and the manifests of the bundled
plugins. Nothing here starts docker.
"""

import ast
import csv
import fnmatch
import importlib.util
import json
import re
import subprocess
import tempfile
import tomllib
import unittest
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from threading import Thread

ROOT = Path(__file__).resolve().parents[1]
TABLE = ROOT / "docker/image-programs.toml"
CLI_IMAGE = ROOT / "docker/Dockerfile.tumult"
MCP_IMAGE = ROOT / "docker/Dockerfile.tumult-mcp"
DAEMON_IMAGE = ROOT / "docker/Dockerfile.tumultd"
LABS_IMAGE = ROOT / "labs/engine/Dockerfile"
PYTHON_IMAGES = (
    "chaos-lab/agent/Dockerfile",
    "chaos-lab/targets/api/Dockerfile",
    "dr-lab/targets/orders/Dockerfile",
    "forecastd/Dockerfile",
    "labs/engine/Dockerfile",
    "perf-lab/targets/shop/Dockerfile",
)
SYSTEM_POLICY = "/etc/tumult/tools.toon"
DEMO = ROOT / "docker/docker-compose.demo.yml"
KRONIKA = ROOT / "docker/docker-compose.kronika.yml"
LABS = ROOT / "docker/docker-compose.labs.yml"
TUMULT = ROOT / "docker/docker-compose.tumult.yml"
LAUNCHER = ROOT / "scripts/demo-up.sh"
TARGETS = ROOT / "docker/docker-compose.yml"
MAKEFILE = ROOT / "Makefile"
DASHBOARDS = ROOT / "docker/signoz/dashboards"
# A password the stand-in SigNoz takes. No output may show it.
PASSWORD = "pw-of-the-test-9f3c"
# The user of the tumult image, and of the tumult-mcp image built on it.
USER = "10001"
# The services of the images of Tumult in the compose files, and the paths
# each may write. Steps run from a folder of the run in /tmp.
WRITABLE = {
    (DEMO, "tumult-mcp"): {
        "/home/tumult",
        "/journals",
        "/demo",
        "/demo/journals",
        "/tmp",
    },
    (TUMULT, "tumult-mcp"): {"/home/tumult/.tumult", "/workspace", "/tmp"},
    (KRONIKA, "tumultd"): {"/data", "/tmp"},
}
SOCKET = "/var/run/docker.sock:/var/run/docker.sock:ro"
# The one service of the demo stack that holds the socket, and the network it
# shares with tumultd alone.
PROXY = "docker-proxy"
PROXY_NETWORK = "docker-calls"
# What the labs file adds to a service of another file of the stack: tumultd
# runs the demo experiments, and reaches no Docker when Krönika runs alone.
ADDED = {(LABS, "tumultd"): (KRONIKA, "tumultd")}
PLUGINS_PAGE = ROOT / "docs/plugins/index.md"
# The one table of packages that Tumult installs from, built into the binary.
PACKAGES = ROOT / "tumult-plugin/packages.csv"
INSTALL_PAGE = ROOT / "docs/security/install-programs.md"
MANAGERS = ("apt", "apk", "dnf", "pacman", "brew")

# What a runtime stage must never install: a compiler or a build tool.
BUILD_TOOLS = (
    "build-essential",
    "cargo",
    "clang",
    "g++",
    "gcc",
    "make",
    "pkg-config",
    "rustc",
)


def table():
    return tomllib.loads(TABLE.read_text())


def stages(path):
    """The stages of a Dockerfile: for each FROM, its line and its
    instructions, one line each, comments left out."""
    text = re.sub(r"\\\n\s*", " ", path.read_text())
    found = []
    for line in text.splitlines():
        line = " ".join(line.split())
        if not line or line.startswith("#"):
            continue
        if line.startswith("FROM "):
            found.append((line, []))
        elif found:
            found[-1][1].append(line)
    return found


def runtime(path):
    """The FROM line and the instructions of the last stage."""
    return stages(path)[-1]


def installed(lines):
    """The packages that `apt-get install` of these lines installs."""
    names = []
    for line in lines:
        for part in re.findall(r"apt-get install ([^&;]+)", line):
            names += [word for word in part.split() if not word.startswith("-")]
    return set(names)


def manifest_entries():
    """Each entry of each `programs` list of the bundled manifests, with
    the plugin that names it."""
    found = []
    for manifest in sorted((ROOT / "plugins").glob("*/plugin.toon")):
        for listed in re.findall(
            r"^\s+programs\[\d+\]: (.+)$", manifest.read_text(), re.M
        ):
            for entry in next(csv.reader([listed])):
                found.append((manifest.parent.name, entry))
    return found


def alternatives(entry):
    """The names of one entry, and whether it may be missing."""
    return entry.rstrip("?").split("|"), entry.endswith("?")


def native_programs():
    """The programs that the Rust code of the native tools starts by name in
    a Linux image: not those of a test, or of another system."""
    patterns = (
        r'Command::new\("([a-z][\w.-]*)"\)',
        r'_BINARY"\)\s*\.unwrap_or_else\(\|_\| "([a-z][\w-]*)"',
        r'const PROXYD_BIN: &str = "([a-z][\w-]*)"',
        r'kill_command\("([a-z][\w-]*)"',
        r'Command::new\("/bin/([a-z]+)"\)',
    )
    found = set()
    elsewhere = re.compile(
        r'^#\[cfg\(any\(test, (?:all\(unix, )?not\(target_os = "linux"\)\)+\]\n.*?^}\n',
        re.M | re.S,
    )
    for source in ROOT.glob("tumult-*/src/**/*.rs"):
        if "test" in source.name or source.parts[-2].endswith("tests"):
            continue
        if source.is_relative_to(ROOT / "tumult-test-utils"):
            continue
        if source.name in ("not_unix.rs", "other_unix.rs"):
            continue
        text = elsewhere.sub("", source.read_text())
        text = re.split(r"#\[cfg\((?:all\()?test\b", text, maxsplit=1)[0]
        for pattern in patterns:
            found.update(re.findall(pattern, text))
    return found


def service(path, name):
    """The lines of one service of a compose file."""
    text = path.read_text().split(f"\n  {name}:\n", 1)[1]
    return re.split(r"^ {0,2}\S", text, maxsplit=1, flags=re.M)[0]


def services(path):
    """The names of the services of a compose file."""
    text = path.read_text().split("\nservices:\n", 1)[1]
    text = re.split(r"^\S", text, maxsplit=1, flags=re.M)[0]
    return re.findall(r"^  ([\w-]+):$", text, re.M)


def whole_services(path):
    """The services that a compose file starts, without what it adds to the
    service of another file."""
    return [name for name in services(path) if (path, name) not in ADDED]


def mounts(lines):
    """The targets of the volumes of a service, and whether each is
    read-only."""
    found = {}
    for source, target, mode in re.findall(
        r"^      - ([^\s:]+):(/[^:\s]+)(:ro)?$", lines, re.M
    ):
        found[target] = (source, bool(mode))
    return found


def tmpfs(lines):
    """The tmpfs mounts of a service, with their options."""
    listed = re.search(r"^    tmpfs:\n((?:      - .+\n)+)", lines, re.M)
    if not listed:
        return {}
    found = {}
    for entry in re.findall(r"^      - \"?([^\"\n]+)\"?$", listed[1], re.M):
        target, _, options = entry.partition(":")
        found[target] = options
    return found


def users(path):
    """The arguments of each USER of a Dockerfile."""
    return re.findall(r"^USER (\S+)$", path.read_text(), re.M)


def dockerfiles():
    """Every Dockerfile of an image of Tumult: those of docker/ and the
    labs image."""
    return [*sorted((ROOT / "docker").glob("Dockerfile*")), LABS_IMAGE]


def held(lines):
    """The packages and programs that the lines of a runtime stage give:
    each package that apt installs, by name or from a .deb file, each
    program a COPY writes to /usr/local/bin, and each program the build
    runs with --version."""
    there = set()
    for name in installed(lines):
        there.add(Path(name).name.split("_", 1)[0])
    for line in lines:
        there.update(
            re.findall(r"^COPY --from=\S+ \S*/([\w.-]+) /usr/local/bin/", line)
        )
        there.update(re.findall(r"\b([\w.-]+) --version\b", line))
    return there


def experiments(folders):
    """The text of each experiment in these folders, tests left out. A
    name that ends in .toon is one experiment."""
    for folder in folders:
        if folder.endswith(".toon"):
            yield (ROOT / folder).read_text()
            continue
        for path in sorted((ROOT / folder).rglob("*.toon")):
            if "tests" not in path.parts:
                yield path.read_text()


def functions_of(folders):
    """The plugin and function of each script step of the experiments in
    these folders, for the bundled plugins only."""
    bundled = {path.parent.name for path in (ROOT / "plugins").glob("*/plugin.toon")}
    found = set()
    for text in experiments(folders):
        found.update(re.findall(r"^\s+plugin: (\S+)\n\s+function: (\S+)$", text, re.M))
    return {(plugin, function) for plugin, function in found if plugin in bundled}


def plugins_of(folders):
    """The bundled script plugins that the experiments in these folders
    name."""
    return {plugin for plugin, _ in functions_of(folders)}


def manifest_functions():
    """The entries of the `programs` list of each function of each bundled
    manifest, by plugin and function."""
    found = {}
    for manifest in sorted((ROOT / "plugins").glob("*/plugin.toon")):
        for function, listed in re.findall(
            r"^  - name: (\S+)\n(?:    .*\n)*?    programs\[\d+\]: (.+)$",
            manifest.read_text(),
            re.M,
        ):
            found[(manifest.parent.name, function)] = next(csv.reader([listed]))
    return found


def package_rows():
    """The rows of the table that Tumult installs from, by program."""
    return {
        row["program"]: row for row in csv.DictReader(PACKAGES.read_text().splitlines())
    }


def tools_by_program():
    """The bundled tools that need each program."""
    found = {"k6": {"`load:` with k6"}, "oha": {"`load:` with oha"}}
    for plugin, entry in manifest_entries():
        names, optional = alternatives(entry)
        for name in names if not optional else []:
            found.setdefault(name, set()).add(f"`{plugin}`")
    return found


def package_table():
    """The table of the page on installs: one line for the programs that the
    same tools need from the same packages."""
    grouped = {}
    needed_by = tools_by_program()
    for program, row in package_rows().items():
        tools = needed_by.get(program, set())
        named = ", ".join(sorted(tools))
        if len(tools) > 4 or row["apt"] == "coreutils":
            named = "Most script plugins"
        packages = tuple(row[manager] for manager in MANAGERS)
        grouped.setdefault((named, packages), []).append(f"`{program}`")
    lines = []
    for (named, packages), programs in sorted(grouped.items()):
        cells = [f"`{name}`" if name else "none" for name in packages]
        lines.append(f"| {' | '.join([named, ', '.join(programs), *cells])} |")
    return lines


class PackageTableTests(unittest.TestCase):
    """The table that Tumult installs from agrees with the table of the
    images, and the page on installs shows it."""

    def test_the_images_and_an_install_take_a_program_from_the_same_package(self):
        # An image may pin a version in the name, as postgresql-client-16.
        # Its package of the Docker client holds the daemon too: an image
        # does not start that, and an install on a host would.
        rows = package_rows()
        compared = 0
        for program, package in table()["packages"].items():
            if program not in rows or program == "docker":
                continue
            compared += 1
            apt = rows[program]["apt"]
            with self.subTest(program=program, image=package, install=apt):
                self.assertRegex(package, rf"^{re.escape(apt)}(-\d+)?$")
        self.assertGreater(compared, 40)

    def test_a_program_that_debian_lacks_has_no_package_of_apt(self):
        rows = package_rows()
        for program, why in table()["outside"].items():
            if program not in rows or not why.startswith("Not in Debian"):
                continue
            with self.subTest(program=program):
                self.assertEqual(rows[program]["apt"], "")

    def test_each_program_a_tool_needs_has_a_row_and_no_row_is_left_over(self):
        # The proxy daemon is a binary of Tumult itself, and `df` is only in
        # the text of a hint.
        needed = set(tools_by_program()) | {"df", "sh"}
        self.assertEqual(sorted(needed), sorted(package_rows()))
        native = set(table()["native"]) - {"tumult-net-proxyd"}
        self.assertEqual(sorted(native - set(package_rows())), [])

    def test_the_page_on_installs_shows_the_table(self):
        page = INSTALL_PAGE.read_text()
        shown = [line for line in page.splitlines() if line.count(" | ") == 6]
        self.assertEqual(shown[1:], package_table())


class ProgramTableTests(unittest.TestCase):
    """Every program that a bundled tool starts has a row in the table, and
    the tumult image installs the package of each row."""

    def test_every_program_a_bundled_tool_names_has_a_row(self):
        rows = table()
        known = set(rows["packages"]) | set(rows["outside"])
        named = {
            name for _, entry in manifest_entries() for name in alternatives(entry)[0]
        }
        named |= set(rows["native"])
        self.assertEqual(sorted(named - known), [], "programs with no row")
        self.assertEqual(sorted(known - named), [], "rows no tool names")

    def test_the_native_list_names_each_program_the_native_tools_start(self):
        self.assertEqual(sorted(native_programs()), sorted(table()["native"]))

    def test_each_needed_program_has_a_package_or_says_why_not(self):
        rows = table()
        for plugin, entry in manifest_entries():
            names, optional = alternatives(entry)
            if optional or any(name in rows["packages"] for name in names):
                continue
            with self.subTest(plugin=plugin, entry=entry):
                self.assertTrue(all(name in rows["outside"] for name in names))

    def test_each_image_that_runs_tools_has_a_row(self):
        # Each image that runs the tools holds the proxy daemon of
        # tumult-net. tumult-mcp is built on the tumult image.
        runs_tools = {
            path.relative_to(ROOT).as_posix()
            for path in dockerfiles()
            if re.search(
                r"(?m)^COPY --from=\S+ \S*/tumult-net-proxyd ", path.read_text()
            )
        }
        listed = {setup["dockerfile"] for setup in table()["images"].values()}
        self.assertEqual(sorted(listed), sorted(runs_tools))

    def test_each_image_holds_the_programs_of_the_plugins_it_runs(self):
        rows = table()
        for image, setup in sorted(rows["images"].items()):
            _, lines = runtime(ROOT / setup["dockerfile"])
            there = held(lines) | set(rows["base"])
            outside = {**rows["outside"], **setup.get("outside", {})}
            runs = setup["plugins"]
            needed = [
                entry
                for plugin, entry in manifest_entries()
                if runs == "all" or plugin in runs
            ]
            for entry in [*needed, *rows["native"]]:
                names, optional = alternatives(entry)
                if optional or any(
                    name in there or rows["packages"].get(name) in there
                    for name in names
                ):
                    continue
                with self.subTest(image=image, entry=entry):
                    self.assertEqual([n for n in names if n not in outside], [])

    def test_each_stack_runs_the_plugins_its_image_lists(self):
        for image, setup in sorted(table()["images"].items()):
            if setup["plugins"] == "all":
                continue
            with self.subTest(image=image):
                found = plugins_of(setup["experiments"])
                self.assertEqual(sorted(found), sorted(setup["plugins"]))

    def test_each_function_a_stack_runs_finds_its_programs_in_its_image(self):
        # A program that an image does not hold is no gap while no
        # experiment of its stack runs a function that needs it.
        rows = table()
        programs = manifest_functions()
        for image, setup in sorted(rows["images"].items()):
            if setup["plugins"] == "all":
                continue
            _, lines = runtime(ROOT / setup["dockerfile"])
            there = held(lines) | set(rows["base"])
            for plugin, function in sorted(functions_of(setup["experiments"])):
                for entry in programs.get((plugin, function), []):
                    names, optional = alternatives(entry)
                    with self.subTest(image=image, function=function, entry=entry):
                        self.assertTrue(
                            optional
                            or any(
                                name in there or rows["packages"].get(name) in there
                                for name in names
                            )
                        )

    def test_the_tumult_image_installs_the_package_of_each_row(self):
        rows = table()
        _, lines = runtime(CLI_IMAGE)
        there = held(lines) | set(rows["base"])
        for program, package in rows["packages"].items():
            with self.subTest(program=program, package=package):
                if package == "tumult":
                    copy = f"COPY --from=builder /build/target/release/{program} /usr/local/bin/"
                    self.assertIn(copy, lines)
                    continue
                self.assertIn(package, there)

    def test_the_tumult_image_runs_on_debian_slim_with_no_build_tools(self):
        base, lines = runtime(CLI_IMAGE)
        self.assertEqual(base, "FROM debian:trixie-slim AS runtime")
        self.assertEqual(sorted(installed(lines) & set(BUILD_TOOLS)), [])
        copies = " ".join(line for line in lines if line.startswith("COPY --from="))
        self.assertNotIn("cargo", copies.replace("/build/target", ""))
        self.assertNotIn("rustup", copies)

    def test_a_python_image_leaves_its_installer_behind(self):
        # A service never installs a package, and pip has flaws of its own.
        for name in PYTHON_IMAGES:
            with self.subTest(image=name):
                _, lines = runtime(ROOT / name)
                self.assertIn("python -m pip uninstall -y pip", " ".join(lines))

    def test_stress_ng_comes_without_the_graphics_libraries(self):
        """The package of Debian needs Mesa, LLVM and libexpat for a GPU test
        that no tool runs. A stage builds the same source without them."""
        for name in ("tumult", "tumultd"):
            text = (ROOT / f"docker/Dockerfile.{name}").read_text(encoding="utf-8")
            with self.subTest(image=name):
                self.assertIn("apt-get source stress-ng", text)
                self.assertIn("from=stress-ng", text)
                _, lines = runtime(ROOT / f"docker/Dockerfile.{name}")
                last = "\n".join(lines)
                self.assertIn("/deb/stress-ng_*.deb", last)
                self.assertNotRegex(last, r"\sstress-ng\s")

    def test_the_mysql_client_takes_a_server_with_a_certificate_of_its_own(self):
        _, lines = runtime(CLI_IMAGE)
        self.assertIn(
            "printf '%s\\n' '[client]' 'ssl-verify-server-cert=0'"
            " > /etc/mysql/conf.d/tumult.cnf",
            " ".join(lines),
        )

    def test_the_tumult_image_keeps_no_package_lists(self):
        _, lines = runtime(CLI_IMAGE)
        for line in lines:
            if "apt-get install" not in line:
                continue
            with self.subTest(line=line[:60]):
                self.assertIn("rm -rf /var/lib/apt/lists/*", line)

    def test_the_plugins_page_shows_the_table(self):
        rows = table()
        page = PLUGINS_PAGE.read_text()
        by_package = {}
        for program, package in rows["packages"].items():
            by_package.setdefault(package, []).append(f"`{program}`")
        for package, programs in sorted(by_package.items()):
            with self.subTest(package=package):
                row = f"| `{package}` | {', '.join(sorted(programs))} |"
                self.assertTrue(row in page, row)
        for program, why in sorted(rows["outside"].items()):
            with self.subTest(program=program):
                row = f"| `{program}` | {why} |"
                self.assertTrue(row in page, row)

    def test_the_plugins_page_says_which_image_runs_which_plugins(self):
        page = PLUGINS_PAGE.read_text()
        part = page.split("\n### Which image runs which tools\n", 1)[1]
        lines = [line for line in part.splitlines() if line.startswith("| ")]
        for image, setup in sorted(table()["images"].items()):
            plugins = setup["plugins"]
            runs = "All" if plugins == "all" else ", ".join(f"`{p}`" for p in plugins)
            row = [
                line
                for line in lines
                if line.split("|")[1].split()[0].strip("`,").lower() == image
            ]
            with self.subTest(image=image):
                self.assertEqual(len(row), 1, image)
                self.assertEqual(row[0].split("|")[2].strip(), runs)
                for program in setup.get("outside", {}):
                    self.assertIn(f"`{program}`", row[0].split("|")[3])


class ImageUserTests(unittest.TestCase):
    """The images run as a fixed user that is not root, and the policy files
    in them stay root-owned, as the policy reader wants."""

    def test_the_tumult_image_runs_as_a_fixed_user_that_is_not_root(self):
        _, lines = runtime(CLI_IMAGE)
        made = " ".join(line for line in lines if "useradd" in line)
        self.assertIn(f"--uid {USER}", made)
        self.assertIn("--create-home", made)
        self.assertEqual(users(CLI_IMAGE)[-1], f"{USER}:{USER}")

    def test_the_mcp_image_keeps_the_user_of_its_base(self):
        self.assertEqual(users(MCP_IMAGE), [])
        image = MCP_IMAGE.read_text()
        self.assertIn("ARG BASE=tumult\nFROM ${BASE}\n", image)

    def test_the_daemon_image_runs_as_a_user_that_is_not_root(self):
        self.assertNotIn(users(DAEMON_IMAGE)[-1].split(":")[0], ("root", "0"))

    def test_the_workspace_of_the_tumult_image_belongs_to_its_user(self):
        _, lines = runtime(CLI_IMAGE)
        self.assertIn(f"install -d -o {USER} -g {USER} /workspace", " ".join(lines))

    def test_each_policy_file_of_an_image_is_root_owned_and_only_root_writes_it(self):
        # COPY makes root the owner. The mode of the file in the build
        # context follows the umask of the checkout, and the policy reader
        # refuses a file that the group may write, so the COPY sets it.
        copied = 0
        for image in dockerfiles():
            for line in image.read_text().splitlines():
                if not (line.startswith("COPY ") and "policies/" in line):
                    continue
                copied += 1
                with self.subTest(image=image.relative_to(ROOT).as_posix(), line=line):
                    self.assertIn(" --chmod=0644 ", line)
                    self.assertNotIn("--chown", line)
        self.assertGreaterEqual(copied, 3)

    def test_the_folder_of_each_policy_file_is_made_before_the_file(self):
        # BuildKit gives a folder that COPY makes the mode of --chmod. 0644
        # on a folder lets no user but root in, so Tumult could not read its
        # policy and refused every run. The tumult-mcp image runs as the user
        # of its base, so the base makes the folder.
        for image in dockerfiles():
            _, lines = runtime(image)
            before = runtime(CLI_IMAGE)[1] if image == MCP_IMAGE else []
            for at, line in enumerate(lines):
                if not (line.startswith("COPY ") and "policies/" in line):
                    continue
                folder = Path(line.split()[-1]).parent.as_posix()
                made = " ".join([*before, *lines[:at]])
                with self.subTest(image=image.relative_to(ROOT).as_posix()):
                    self.assertRegex(
                        made,
                        (
                            rf"install -d -m 0755 /etc/tumult.*{re.escape(folder)}(\s|$)"
                            if folder != "/etc/tumult"
                            else r"install -d -m 0755 /etc/tumult(\s|$)"
                        ),
                    )

    def test_no_image_has_the_system_policy_beside_a_named_one(self):
        # Tumult does not start when the system policy file is there and
        # TUMULT_TOOL_POLICY names another. Only the labs image has the
        # system file, and its stack names none.
        system = [
            image.relative_to(ROOT).as_posix()
            for image in dockerfiles()
            for line in image.read_text().splitlines()
            if line.startswith("COPY ") and line.endswith(f" {SYSTEM_POLICY}")
        ]
        self.assertEqual(system, ["labs/engine/Dockerfile"])
        self.assertNotIn("TUMULT_TOOL_POLICY", service(LABS, "labs"))
        for path in sorted((ROOT / "docker").glob("docker-compose*.yml")):
            with self.subTest(file=path.name):
                self.assertNotIn(SYSTEM_POLICY, path.read_text())


class ImagePageTests(unittest.TestCase):
    """The deployment page says what each image is: its user, what it may
    write, and where it holds the Docker socket."""

    def test_the_deployment_page_has_a_row_for_each_image(self):
        page = (ROOT / "docs/guides/production-deployment.md").read_text()
        images = page.split("\n### The images\n", 1)[1].split("\n## ", 1)[0]
        for image, user in (
            ("tumult", "tumult"),
            ("tumult-mcp", "tumult"),
            ("tumultd", "kronika"),
        ):
            with self.subTest(image=image):
                self.assertRegex(images, rf"(?m)^\| `{image}`[^|]*\| `{user}`, {USER}")
        self.assertIn("DOCKER_SOCKET_GID", images)
        self.assertIn("It may be mounted with `noexec`", images)


class ComposeHardeningTests(unittest.TestCase):
    """In the compose files, the services of the images of Tumult run with a
    read-only root and write only the paths they need."""

    def test_each_service_has_a_read_only_root(self):
        for path, name in WRITABLE:
            with self.subTest(file=path.name, service=name):
                self.assertIn("\n    read_only: true\n", service(path, name))

    def test_each_service_writes_only_the_paths_it_needs(self):
        for (path, name), allowed in WRITABLE.items():
            lines = service(path, name)
            writable = {
                target
                for target, (_, read_only) in mounts(lines).items()
                if not read_only
            }
            writable |= set(tmpfs(lines))
            with self.subTest(file=path.name, service=name):
                self.assertEqual(writable, allowed)

    def test_each_service_has_a_tmp_for_the_folders_of_its_runs(self):
        # Docker mounts it with noexec; a step then starts its programs
        # through links (tumult-plugin, programs.rs).
        for path, name in WRITABLE:
            with self.subTest(file=path.name, service=name):
                self.assertIn("/tmp", tmpfs(service(path, name)))

    def test_the_demo_server_writes_at_the_top_of_its_workspace(self):
        # A run with no journal_path writes its journal there, as the Tour
        # and an agent of make mcp-token do.
        lines = service(DEMO, "tumult-mcp")
        workspace = re.search(r"TUMULT_MCP_WORKSPACE: (\S+)", lines)[1]
        self.assertIn(f"uid={USER}", tmpfs(lines).get(workspace, ""))

    def test_no_service_runs_as_root(self):
        for path, name in WRITABLE:
            user = re.search(r"^    user: (.+)$", service(path, name), re.M)
            with self.subTest(file=path.name, service=name):
                self.assertIsNone(user)

    def test_a_service_with_the_docker_socket_joins_its_group(self):
        for path, name in (*WRITABLE, *ADDED, (LABS, PROXY)):
            lines = service(path, name)
            held = "docker.sock" in lines
            with self.subTest(file=path.name, service=name):
                self.assertEqual(SOCKET in lines, held)
                joins = '\n    group_add: ["${DOCKER_SOCKET_GID:-0}"]\n' in lines
                self.assertEqual(joins, held)

    def test_only_the_docker_proxy_holds_the_docker_socket(self):
        # Every compose file of the repository, so a new one is read too.
        listed = subprocess.run(
            ["git", "-C", str(ROOT), "ls-files", "--", "*compose*.yml", "*.yaml"],
            capture_output=True,
            text=True,
            timeout=30,
            check=True,
        ).stdout.split()
        files = [
            ROOT / name
            for name in listed
            if "\nservices:\n" in (ROOT / name).read_text()
        ]
        self.assertTrue({DEMO, KRONIKA, LABS, TUMULT, TARGETS} <= set(files))
        holders = [
            (path.name, name)
            for path in files
            for name in services(path)
            if re.search(
                r"^[^#\n]*(docker\.sock|/var/run(/docker)?/?:)",
                service(path, name),
                re.M,
            )
        ]
        self.assertEqual(holders, [(LABS.name, PROXY)])

    def test_the_docker_proxy_has_its_one_right_and_no_port(self):
        lines = service(LABS, PROXY)
        self.assertRegex(
            lines, r"(?m)^    image: python:3\.13-slim@sha256:[0-9a-f]{64}$"
        )
        self.assertIn(f'\n    user: "{USER}:{USER}"\n', lines)
        self.assertIn("\n    read_only: true\n", lines)
        self.assertIn("\n    cap_drop: [ALL]\n", lines)
        self.assertNotIn("cap_add", lines)
        self.assertNotIn("ports:", lines)
        self.assertNotIn("environment:", lines)
        self.assertEqual(
            mounts(lines),
            {
                "/var/run/docker.sock": ("/var/run/docker.sock", True),
                "/proxy.py": ("./docker-proxy/proxy.py", True),
            },
        )
        self.assertIn('test: ["CMD", "python", "-B", "/proxy.py", "--health"]', lines)

    def test_only_tumultd_shares_the_network_of_the_docker_proxy(self):
        text = LABS.read_text()
        self.assertIn(f"\nnetworks:\n  {PROXY_NETWORK}:\n    internal: true\n", text)
        self.assertIn(f"\n    networks: [{PROXY_NETWORK}]\n", service(LABS, PROXY))
        # tumultd keeps the network of the stack.
        self.assertIn(
            f"\n    networks: [default, {PROXY_NETWORK}]\n", service(LABS, "tumultd")
        )
        joined = [
            name
            for path in (DEMO, KRONIKA, LABS, TUMULT)
            for name in services(path)
            if re.search(rf"^    networks:.*{PROXY_NETWORK}", service(path, name), re.M)
        ]
        self.assertEqual(sorted(joined), [PROXY, "tumultd"])

    def test_the_steps_reach_docker_through_the_proxy(self):
        # A step starts with a small environment: the policy of the operator
        # passes DOCKER_HOST on, and names no way to the proxy over HTTP.
        port = re.search(
            r"^PORT = (\d+)$",
            (ROOT / "docker/docker-proxy/proxy.py").read_text(),
            re.M,
        )[1]
        self.assertIn(
            f"\n      DOCKER_HOST: tcp://{PROXY}:{port}\n", service(LABS, "tumultd")
        )
        policy = (ROOT / "docker/policies/demo.toon").read_text()
        self.assertIn("\nstep_env[1]: DOCKER_HOST\n", policy)
        self.assertNotIn(PROXY, policy)

    def test_what_the_labs_file_adds_to_tumultd_gives_it_no_other_right(self):
        lines = service(LABS, "tumultd")
        keys = re.findall(r"^    (\w+):", lines, re.M)
        self.assertEqual(
            sorted(keys),
            ["depends_on", "deploy", "environment", "networks", "volumes"],
        )
        writable = [
            target for target, (_, read_only) in mounts(lines).items() if not read_only
        ]
        self.assertEqual(writable, [])
        # The service it adds to keeps its hardening.
        base = service(KRONIKA, "tumultd")
        self.assertIn("\n    read_only: true\n", base)
        self.assertIn("\n    cap_drop: [ALL]\n", base)
        self.assertIn('\n    security_opt: ["no-new-privileges:true"]\n', base)

    def test_tumultd_of_the_demo_has_what_the_demo_experiments_name(self):
        lines = service(LABS, "tumultd")
        given = mounts(lines)
        self.assertEqual(given["/demo/experiments"], ("../demo/experiments", True))
        # load_scripts of the policy names /demo/examples/k6.
        self.assertEqual(given["/demo/examples"], ("../examples", True))
        self.assertEqual(given["/demo/ssh-key"], ("demo-ssh-key", True))
        self.assertIn(
            "\n      TUMULT_TOOL_POLICY: /etc/tumult/policies/demo.toon\n", lines
        )
        # The home of its user is read-only: a backup goes to a folder of
        # the volume that it may write.
        folder = re.search(r"^      TUMULT_FILES_DIR: (\S+)$", lines, re.M)[1]
        self.assertEqual(Path(folder).parent.as_posix(), "/data")
        self.assertIn("/data", mounts(service(KRONIKA, "tumultd")))

    def test_the_mcp_server_of_the_demo_has_no_key_of_a_target(self):
        self.assertNotIn("ssh-key", service(DEMO, "tumult-mcp"))

    def test_each_named_policy_of_the_stack_is_in_the_image_of_its_service(self):
        for path, name, image in (
            (DEMO, "tumult-mcp", MCP_IMAGE),
            (KRONIKA, "tumultd", DAEMON_IMAGE),
            (LABS, "tumultd", DAEMON_IMAGE),
        ):
            named = re.search(
                r"^      TUMULT_TOOL_POLICY: (\S+)$", service(path, name), re.M
            )[1]
            with self.subTest(file=path.name, service=name):
                copy = f"docker/policies/{Path(named).name} {named}\n"
                self.assertIn(copy, image.read_text())

    def test_no_image_holds_the_test_certificate_of_debian(self):
        """postgresql-common brings ssl-cert, which makes a key and a
        certificate at the build: every copy of the image has the same key."""
        for path in (CLI_IMAGE, DAEMON_IMAGE):
            text = re.sub(r"\\\n\s*", " ", path.read_text())
            makes = [
                line
                for line in text.splitlines()
                if line.startswith("RUN") and "postgresql-common" in line
            ]
            with self.subTest(file=path.name):
                self.assertEqual(len(makes), 1)
                # In the same layer, after the last package that apt puts in.
                last = makes[0].rsplit("apt-get install", 1)[1]
                for file in (
                    "/etc/ssl/private/ssl-cert-snakeoil.key",
                    "/etc/ssl/certs/ssl-cert-snakeoil.pem",
                ):
                    self.assertIn(file, last.split("rm -f ", 1)[-1])
                self.assertIn("find /etc/ssl/certs -xtype l -delete", last)

    def test_the_volumes_of_tumult_mcp_go_to_its_user_before_it_starts(self):
        # A volume of a stack from before kept files that root owns.
        for path in (DEMO, TUMULT):
            server = service(path, "tumult-mcp")
            written = {
                source
                for source, read_only in mounts(server).values()
                if not read_only and not source.startswith(("/", "."))
            }
            lines = service(path, "tumult-mcp-volumes")
            given = mounts(lines)
            command = json.loads(re.search(r"^    command: (.+)$", lines, re.M)[1])
            with self.subTest(file=path.name):
                self.assertIn('\n    user: "0:0"\n', lines)
                self.assertIn("\n    cap_drop: [ALL]\n", lines)
                # Without DAC_OVERRIDE a private folder of the user, such as
                # ~/.tumult, stops the job: root can not read it.
                self.assertIn("\n    cap_add: [CHOWN, DAC_OVERRIDE]\n", lines)
                self.assertIn("\n    network_mode: none\n", lines)
                self.assertIn("\n    read_only: true\n", lines)
                self.assertEqual({source for source, _ in given.values()}, written)
                self.assertEqual(command, ["chown", "-R", f"{USER}:{USER}", *given])
                after = server.split("    depends_on:\n", 1)[1]
                self.assertIn(
                    "      tumult-mcp-volumes:\n"
                    "        condition: service_completed_successfully\n",
                    after,
                )

    def test_each_service_of_the_stack_gains_no_right_it_does_not_need(self):
        # One stays as its image is: signoz is an image of others that runs
        # several servers.
        kept = {"signoz"}
        # Each right a service gets back, and why it needs it.
        rights = {
            # The entry point of the image gives the data folder to the user
            # postgres, and then runs as that user.
            "demo-postgres": "[CHOWN, DAC_OVERRIDE, FOWNER, SETGID, SETUID]",
            # It gives the key to the user of tumultd, locks a sign-in
            # into an empty root, and changes to the user who signs in.
            "demo-sshd": "[CHOWN, DAC_OVERRIDE, FOWNER, SETGID, SETUID, SYS_CHROOT]",
            "tumult-mcp-volumes": "[CHOWN, DAC_OVERRIDE]",
            "report-folder": "[FOWNER]",
            "chaos-setup": "[CHOWN, FOWNER]",
            "dr-setup": "[CHOWN, FOWNER]",
            "lab-setup": "[CHOWN, FOWNER]",
        }
        for path in (DEMO, KRONIKA, LABS):
            for name in whole_services(path):
                if name in kept:
                    continue
                lines = service(path, name)
                with self.subTest(file=path.name, service=name):
                    self.assertRegex(
                        lines, r"\n    cap_drop:(?: \[ALL\]|\n      - ALL)\n"
                    )
                    self.assertRegex(lines, r"no-new-privileges:true")
                    added = re.search(r"^    cap_add: (.+)$", lines, re.M)
                    self.assertEqual(added and added[1], rights.get(name))

    def test_only_short_jobs_and_the_images_of_others_start_as_root(self):
        as_root = {
            name
            for path in (DEMO, KRONIKA, LABS)
            for name in services(path)
            if re.search(r'^    user: "?(root|0)', service(path, name), re.M)
        }
        jobs = {"tumult-mcp-volumes", "report-folder", "chaos-setup", "dr-setup"}
        self.assertEqual(as_root, jobs | {"lab-setup"})
        for path in (DEMO, KRONIKA, LABS):
            for name in jobs.intersection(services(path)):
                lines = service(path, name)
                with self.subTest(service=name):
                    self.assertIn("\n    network_mode: none\n", lines)
                    self.assertIn("\n    read_only: true\n", lines)
                    self.assertIn('\n    restart: "no"\n', lines)

    def test_the_reports_go_to_a_folder_that_a_job_opens_first(self):
        # Docker makes the folder on the host as root when it is not there.
        folder = service(KRONIKA, "report-folder")
        report = service(KRONIKA, "report")
        self.assertIn("\n      - ../demo-out:/out\n", folder)
        self.assertIn("\n      - ../demo-out:/out\n", report)
        self.assertIn(
            "      report-folder:\n"
            "        condition: service_completed_successfully\n",
            report,
        )
        self.assertIn("\n    read_only: true\n", report)
        # Everyone can still change and delete the files on the host.
        self.assertIn("umask 000", report)

    def test_the_demo_app_and_its_traffic_have_a_read_only_root(self):
        for name in ("demo-app", "demo-traffic", "tumult-collector"):
            with self.subTest(service=name):
                self.assertIn("\n    read_only: true\n", service(DEMO, name))

    def test_the_debug_pages_of_the_collector_stay_in_its_container(self):
        # They show the traces that pass, and nothing in the stacks reads
        # them.
        config = (ROOT / "docker/tumult-collector/config.yaml").read_text()
        pages = re.search(
            r"^  zpages:\n(?:    #.*\n)*    endpoint: (\S+)$", config, re.M
        )
        self.assertEqual(pages[1], "127.0.0.1:55679")

    def test_the_ssh_key_of_the_demo_goes_to_the_user_of_tumultd(self):
        made = " ".join(line for line in runtime(DAEMON_IMAGE)[1] if "useradd" in line)
        self.assertIn(f"--uid {USER} kronika", made)
        command = re.search(
            r'^      - "(cp /test_key .+)"$', service(DEMO, "demo-sshd"), re.M
        )
        self.assertIn(f"chown {USER}:{USER} /demo/ssh-key/id_ed25519", command[1])

    def test_the_start_gives_compose_the_group_of_the_docker_socket(self):
        # The group of the socket as a container sees it: a Linux host and
        # Docker Desktop give it different owners.
        launcher = LAUNCHER.read_text()
        self.assertRegex(
            launcher,
            r'set_value DOCKER_SOCKET_GID "\$\(socket_group\)"',
        )
        self.assertTrue("-c %g /var/run/docker.sock" in launcher)
        build = launcher.index("\nbuild_images\n")
        self.assertLess(build, launcher.index("\nset_value DOCKER_SOCKET_GID"))


class StandInSignoz(BaseHTTPRequestHandler):
    """A SigNoz with an account or none: it logs each request, takes the
    sign-in with PASSWORD, and takes a dashboard only with the token."""

    calls = []
    account = False

    def do_POST(self):  # noqa: N802 - the name http.server calls
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        self.calls.append(self.path)
        if self.path == "/api/v1/login":
            ok = self.account and json.loads(body).get("password") == PASSWORD
            refused = {"status": "error", "error": "invalid credentials"}
            self.answer(
                200 if ok else 401, {"data": {"accessJwt": "jwt"}} if ok else refused
            )
            return
        signed = self.headers.get("Authorization") == "Bearer jwt"
        self.answer(200 if signed else 401, {"status": "ok" if signed else "error"})

    def answer(self, code, body):
        data = json.dumps(body).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def log_message(self, *args):
        pass


class SignozDashboardTests(unittest.TestCase):
    """The import of the SigNoz dashboards on a fresh SigNoz, which has no
    account yet, stops at the first refusal with one line that says what
    to do. With an account it imports each dashboard. No password shows."""

    def run_import(self, account, env):
        StandInSignoz.calls = []
        StandInSignoz.account = account
        server = HTTPServer(("127.0.0.1", 0), StandInSignoz)
        Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        url = f"http://127.0.0.1:{server.server_port}"
        clean = {"PATH": "/usr/local/bin:/usr/bin:/bin"}
        done = subprocess.run(
            ["bash", str(DASHBOARDS / "import-dashboards.sh"), url],
            capture_output=True,
            text=True,
            env={**clean, **env},
            timeout=120,
            check=False,
        )
        return done, url

    def test_a_signoz_with_no_account_stops_at_the_first_dashboard(self):
        done, url = self.run_import(False, {})
        output = done.stdout + done.stderr
        self.assertNotEqual(done.returncode, 0)
        self.assertEqual(StandInSignoz.calls, ["/api/v1/dashboards"])
        self.assertEqual(output.count("FAILED"), 0, output)
        fix = [line for line in output.splitlines() if "SIGNOZ_EMAIL" in line]
        self.assertEqual(len(fix), 1, output)
        self.assertIn(url, fix[0])
        self.assertIn("make dashboards", fix[0])

    def test_a_signoz_with_an_account_takes_every_dashboard(self):
        env = {"SIGNOZ_EMAIL": "admin@example.test", "SIGNOZ_PASSWORD": PASSWORD}
        done, _ = self.run_import(True, env)
        output = done.stdout + done.stderr
        files = len(list(DASHBOARDS.glob("*.json")))
        self.assertEqual(done.returncode, 0, output)
        self.assertEqual(StandInSignoz.calls.count("/api/v1/dashboards"), files)
        self.assertIn(f"Done: {files} imported, 0 failed.", output)
        self.assertNotIn(PASSWORD, output)

    def test_a_wrong_password_is_not_shown(self):
        env = {"SIGNOZ_EMAIL": "admin@example.test", "SIGNOZ_PASSWORD": PASSWORD}
        done, _ = self.run_import(False, env)
        self.assertNotEqual(done.returncode, 0)
        self.assertNotIn(PASSWORD, done.stdout + done.stderr)
        self.assertNotIn("/api/v1/dashboards", StandInSignoz.calls)

    def test_the_start_passes_the_account_of_env_to_the_import(self):
        launcher = LAUNCHER.read_text()
        line = re.search(r"^.*import-dashboards\.sh.*$", launcher, re.M)[0]
        self.assertIn('SIGNOZ_EMAIL="${SIGNOZ_EMAIL:-$(value SIGNOZ_EMAIL)}"', line)
        self.assertIn(
            'SIGNOZ_PASSWORD="${SIGNOZ_PASSWORD:-$(value SIGNOZ_PASSWORD)}"', line
        )


def make_recipe(target):
    """The lines of the recipe of one target of the Makefile."""
    text = MAKEFILE.read_text().split(f"\n{target}:\n", 1)[1]
    return re.split(r"^\S", text, maxsplit=1, flags=re.M)[0]


class TargetsProjectTests(unittest.TestCase):
    """The test targets of install.sh (make up-targets) are a compose
    project of their own. With no name they were the project `docker`, the
    name of the folder, which other files of that folder share."""

    def test_the_targets_are_a_project_of_their_own(self):
        self.assertRegex(TARGETS.read_text(), r"(?m)^name: tumult-targets$")

    def test_each_target_keeps_the_container_name_the_examples_use(self):
        for name in services(TARGETS):
            with self.subTest(service=name):
                self.assertRegex(
                    service(TARGETS, name),
                    rf"(?m)^    container_name: docker-{name}-1$",
                )

    def test_the_targets_have_a_network_and_an_sshd_image_by_name(self):
        text = TARGETS.read_text()
        self.assertIn("\nnetworks:\n  tumult-e2e:\n    name: tumult-e2e\n", text)
        for name in services(TARGETS):
            with self.subTest(service=name):
                self.assertIn(
                    "    networks:\n      - tumult-e2e\n", service(TARGETS, name)
                )
        self.assertIn("\n    image: tumult-sshd:lab\n", service(TARGETS, "sshd"))

    def test_make_runs_the_observability_bundle_in_the_project_of_the_targets(self):
        self.assertRegex(
            MAKEFILE.read_text(),
            r"(?m)^COMPOSE_OBSERVE = docker compose -p tumult-targets "
            r"-f docker/docker-compose.observability.yml$",
        )

    def test_a_start_of_the_targets_first_stops_the_targets_of_the_old_project(self):
        # Only the services of the targets file: the project `docker` may
        # hold the containers of another file of the folder.
        old = "$(OLD_TARGETS) down"
        self.assertRegex(
            MAKEFILE.read_text(),
            r"(?m)^OLD_TARGETS = docker compose -p docker -f docker/docker-compose.yml$",
        )
        for target in ("up", "up-targets"):
            recipe = make_recipe(target)
            with self.subTest(target=target):
                self.assertIn(old, recipe.splitlines()[0])
                self.assertNotIn("-v", recipe.splitlines()[0].split(old, 1)[1])
                self.assertNotIn("--remove-orphans", recipe)

    def test_the_examples_proof_starts_the_targets_in_their_project(self):
        workflow = (ROOT / ".github/workflows/examples-proof.yml").read_text()
        self.assertNotIn("-p docker", workflow)


def published_ports(path):
    """Each entry under a `ports:` of a compose file, without its quotes
    and its comment."""
    found = []
    lines = iter(path.read_text().splitlines())
    for line in lines:
        if not re.match(r"^ +ports:", line):
            continue
        listed = line.split("ports:", 1)[1].split(" #", 1)[0].strip()
        if listed:
            # The inline form: a list of quoted entries, and nothing else.
            entries = re.findall(r'"([^"]*)"', listed)
            assert listed == json.dumps(entries), f"{path}: {line.strip()}"
            found += entries
            continue
        indent = len(line) - len(line.lstrip())
        for entry in lines:
            text = entry.strip()
            if text.startswith("#"):
                continue
            if not text or len(entry) - len(entry.lstrip()) <= indent:
                break
            assert text.startswith("- "), f"{path}: {text}"
            found.append(text[2:].split(" #", 1)[0].strip().strip("\"'"))
    return found


def compose_files():
    """Every compose file that git tracks."""
    listed = subprocess.run(
        ["git", "-C", str(ROOT), "ls-files"], capture_output=True, text=True, check=True
    )
    return [
        ROOT / name
        for name in listed.stdout.splitlines()
        if re.search(r"compose[^/]*\.ya?ml$", name)
    ]


class PublishedPortTests(unittest.TestCase):
    """A port of a stack is for this machine, unless its operator names
    another address."""

    # The demo is one stack for one machine: no setting opens it.
    FIXED = {DEMO, KRONIKA, LABS}
    SETTING = "${TUMULT_BIND_ADDRESS:-127.0.0.1}"
    PORT = r"(\d+|\$\{[A-Z_]+:(-\d+|\?[^}]+)\}):\d+"

    def test_each_published_port_is_on_loopback_by_default(self):
        for path in compose_files():
            opens = path.parent.name in {"docker", "collector"}
            address = self.SETTING if opens else "127.0.0.1"
            if path in self.FIXED:
                address = "127.0.0.1"
            for port in published_ports(path):
                with self.subTest(file=str(path.relative_to(ROOT)), port=port):
                    self.assertRegex(port, rf"^{re.escape(address)}:{self.PORT}$")

    def test_the_test_reads_every_port_of_the_stacks(self):
        # A reader that finds nothing would pass every file.
        chaos = ROOT / "chaos-lab/docker-compose.yml"
        for path, count in ((TARGETS, 5), (TUMULT, 1), (DEMO, 6), (chaos, 1)):
            with self.subTest(file=path.name):
                self.assertIn(path, compose_files())
                self.assertEqual(len(published_ports(path)), count)

    def test_each_docker_run_that_is_shown_publishes_on_loopback(self):
        # In the docs, the release text and the scripts. The release notes
        # and the changelog record the past.
        shown = subprocess.run(
            ["git", "-C", str(ROOT), "grep", "-nE", r"docker run.* (-p|--publish)[ =]"]
            + ["--", ".", ":!CHANGELOG.md", ":!docs/releases"]
            + [":!scripts/test-container-images.py"],
            capture_output=True,
            text=True,
        ).stdout.splitlines()
        self.assertTrue(any("release.yml" in line for line in shown), shown)
        for line in shown:
            with self.subTest(line=line):
                for port in re.findall(r" (?:-p|--publish)[ =](\S+)", line):
                    self.assertRegex(port.strip("\"'"), r"^127\.0\.0\.1:")

    def test_the_otel_example_reaches_the_daemon_on_the_network_of_the_demo(self):
        # The demo publishes its ports on loopback, which a container does
        # not reach through the address of the host.
        example = ROOT / "examples/otel/docker-compose.yml"
        collector = service(example, "otel-collector")
        self.assertIn("\n    networks: [default, demo]\n", collector)
        self.assertIn(
            "TUMULTD_OTLP_ENDPOINT: ${TUMULTD_OTLP_ENDPOINT:-tumultd:4317}\n", collector
        )
        self.assertIn(
            "\nnetworks:\n  demo:\n    name: tumult-demo\n    external: true\n",
            example.read_text(),
        )
        self.assertIn("\n    name: tumult-demo\n", DEMO.read_text())
        self.assertIn(':4317"\n', service(KRONIKA, "tumultd"))
        pipeline = (ROOT / "examples/otel/otel-collector.yaml").read_text()
        guide = (ROOT / "docs/guides/entity-events.md").read_text()
        for text in (pipeline, guide):
            defaults = set(re.findall(r"TUMULTD_OTLP_ENDPOINT:-([^}]+)\}", text))
            self.assertEqual(defaults, {"tumultd:4317"})

    def test_each_collector_in_a_container_listens_to_the_other_containers(self):
        # With no endpoint a Collector listens on localhost, which in a
        # container is the container alone. It says nothing, and what the
        # apps send is lost.
        found = [
            path
            for folder in ("docker", "examples", "collector")
            for path in sorted((ROOT / folder).rglob("*.yaml"))
            if re.search(r"^  otlp:\n    protocols:\n", path.read_text(), re.M)
        ]
        self.assertIn(ROOT / "examples/otel/otel-collector.yaml", found)
        for path in found:
            with self.subTest(file=str(path.relative_to(ROOT))):
                self.assertNotRegex(
                    path.read_text(),
                    r"(?m)^      (?:grpc|http):[ ]*(?:\{\})?[ ]*\n(?!        )",
                )


def load_ports():
    spec = importlib.util.spec_from_file_location(
        "ports", ROOT / "scripts/proof/ports.py"
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def strings_of(path):
    """The text a file runs with: the string values of a Python file but
    its docstrings, or the lines of any other file that are no comment."""
    text = path.read_text()
    if path.suffix != ".py":
        return [line for line in text.splitlines() if not line.lstrip().startswith("#")]
    tree = ast.parse(text)
    docs = {
        id(node.body[0].value)
        for node in ast.walk(tree)
        if isinstance(node, (ast.Module, ast.FunctionDef, ast.ClassDef))
        and node.body
        and isinstance(node.body[0], ast.Expr)
        and isinstance(node.body[0].value, ast.Constant)
    }
    return [
        node.value
        for node in ast.walk(tree)
        if isinstance(node, ast.Constant)
        and isinstance(node.value, str)
        and id(node) not in docs
    ]


class StackPortTests(unittest.TestCase):
    """The proofs, demo/proof/validate.py and make dashboards follow the
    port settings of .env: one helper reads them."""

    def test_the_defaults_of_the_helper_are_those_of_env_example(self):
        example = (ROOT / ".env.example").read_text()
        listed = dict(re.findall(r"^# (\w+_PORT)=(\d+)$", example, re.M))
        ports = load_ports()
        self.assertEqual({k: int(v) for k, v in listed.items()}, ports.DEFAULTS)

    def test_the_environment_comes_first_then_env_then_the_default(self):
        ports = load_ports()
        with tempfile.TemporaryDirectory() as folder:
            env_file = Path(folder) / ".env"
            self.assertEqual(ports.port("LABS_PORT", {}, env_file), 8088)
            env_file.write_text("LABS_PORT=9088\nSIGNOZ_PORT=\n")
            self.assertEqual(ports.port("LABS_PORT", {}, env_file), 9088)
            self.assertEqual(ports.port("SIGNOZ_PORT", {}, env_file), 3301)
            given = {"LABS_PORT": "7088"}
            self.assertEqual(ports.port("LABS_PORT", given, env_file), 7088)
            with self.assertRaises(ValueError):
                ports.port("LABS_PORT", {"LABS_PORT": "80; true"}, env_file)

    def test_no_proof_names_a_port_of_the_stack(self):
        ports = load_ports()
        numbers = "|".join(str(number) for number in ports.DEFAULTS.values())
        named = re.compile(rf"(?:localhost|127\.0\.0\.1):(?:{numbers})\b")
        files = [
            path
            for path in sorted((ROOT / "scripts/proof").rglob("*"))
            if path.suffix in (".py", ".sh") and path.name != "ports.py"
        ]
        files.append(ROOT / "demo/proof/validate.py")
        for path in files:
            found = [text for text in strings_of(path) if named.search(text)]
            with self.subTest(file=path.relative_to(ROOT).as_posix()):
                self.assertEqual(found, [])

    def test_the_how_to_pages_say_that_env_moves_the_ports(self):
        page = (ROOT / "docs/get-started/index.md").read_text()
        self.assertIn("A setting\nin `.env`, such as `LABS_PORT`, moves a port", page)

    def test_make_dashboards_asks_the_helper_for_the_port_of_signoz(self):
        recipe = make_recipe("dashboards")
        self.assertNotRegex(recipe, r"localhost:3301|127\.0\.0\.1:3301")
        self.assertIn("scripts/proof/ports.py SIGNOZ_PORT", recipe)


def section(path, heading):
    """The text of one `##` section of a markdown file."""
    text = path.read_text().split(f"\n## {heading}\n", 1)[1]
    return text.split("\n## ", 1)[0]


class ReleaseOrderTests(unittest.TestCase):
    """A release runs install.sh and the scans before its tag, so a tag is
    not moved again after a finding."""

    def test_the_release_order_puts_install_and_the_scans_before_the_tag(self):
        steps = section(ROOT / "CONTRIBUTING.md", "Release order")
        parts = re.split(r"(?m)^(\d+)\. ", steps)[1:]
        numbered = list(zip(parts[::2], parts[1::2]))
        self.assertEqual(
            [int(n) for n, _ in numbered], list(range(1, len(numbered) + 1))
        )
        texts = [text for _, text in numbered]

        def first(word):
            return next(i for i, text in enumerate(texts) if word in text)

        tag = first("git tag")
        self.assertLess(first("install.sh"), tag)
        self.assertLess(first("trivy image"), tag)
        self.assertLess(first("whole history"), tag)

    def test_the_scan_before_the_tag_uses_the_settings_of_the_release(self):
        steps = section(ROOT / "CONTRIBUTING.md", "Release order")
        release = (ROOT / ".github/workflows/release.yml").read_text()
        settings = "--severity HIGH,CRITICAL --ignore-unfixed --exit-code 1"
        self.assertIn(settings, release)
        self.assertIn(settings, steps)
        version = re.search(r'TRIVY_VERSION: "([\d.]+)"', release)[1]
        self.assertIn(f"trivy {version}", steps)


class ProofTagTests(unittest.TestCase):
    """The pull proof of the images takes the newest release of
    CHANGELOG.md by default, so its default can not go stale."""

    PROOF = ROOT / "scripts/proof/images/proof.sh"

    def test_the_default_tag_is_the_newest_release_of_the_changelog(self):
        text = self.PROOF.read_text()
        self.assertRegex(text, r'(?m)^tag="\$\{PROOF_TAG:-v\$\(newest_release\)\}"$')
        function = re.search(r"(?ms)^newest_release\(\) \{\n.*?^\}\n", text)[0]
        found = subprocess.run(
            ["bash", "-c", f'repo="$1"\n{function}newest_release', "-", str(ROOT)],
            capture_output=True,
            text=True,
            check=True,
            timeout=30,
        ).stdout.strip()
        changelog = (ROOT / "CHANGELOG.md").read_text()
        newest = re.search(
            r"^## \[(\d+\.\d+\.\d+)\] - \d{4}-\d{2}-\d{2}$", changelog, re.M
        )
        self.assertEqual(found, newest[1])

    def test_no_line_of_the_proof_names_a_release_as_the_default(self):
        self.assertNotRegex(self.PROOF.read_text(), r"default v\d")


def left_out(path, patterns):
    """Whether the .dockerignore `patterns` keep path out of the build. The
    last pattern that fits path or a folder above it decides, as in Docker."""
    parts = path.split("/")
    out = False
    for pattern in patterns:
        keep = pattern.startswith("!")
        rule = pattern.removeprefix("!").strip("/")
        tail = rule.removeprefix("**/")
        for end in range(1, len(parts) + 1):
            starts = range(end) if tail != rule else (0,)
            if any(
                end - start == tail.count("/") + 1
                and fnmatch.fnmatchcase("/".join(parts[start:end]), tail)
                for start in starts
            ):
                out = not keep
                break
    return out


class BuildContextTests(unittest.TestCase):
    """`COPY . .` takes the whole folder. A file that the demo or a person
    writes there would build every program again, for half an hour, and .env
    holds tokens."""

    def setUp(self):
        lines = (ROOT / ".dockerignore").read_text().splitlines()
        self.patterns = [x for x in lines if x.strip() and not x.startswith("#")]

    def test_what_a_start_of_the_demo_writes_is_in_no_build(self):
        for path in (
            ".env",
            ".env.local",
            ".env.bak",
            "demo-out/report.html",
            "docs-shots-out/a.png",
            "labs/journey/shots/a.png",
            "labs/kit/labkit/__pycache__/a.pyc",
            ".ruff_cache/a",
            ".quality-venv/bin/python",
            "web/node_modules/a/b.js",
            "web/build/index.html",
            "web/.svelte-kit/a",
            "web/test-results/a",
            "web/playwright-report/a",
            "lake.duckdb",
            "demo/proof/topology/store.duckdb.wal",
            "experiment.toon",
            "journal.toon",
            "target/release/tumult",
            "demo/app/target/a",
        ):
            with self.subTest(path=path):
                self.assertTrue(left_out(path, self.patterns))

    def test_what_a_build_needs_is_in_it(self):
        for path in (
            "Cargo.lock",
            "README.md",
            "examples/redis-chaos.toon",
            "gamedays/q4.gameday.toon",
            "plugins/tumult-process/plugin.toon",
            "tumult-cli/src/main.rs",
            "web/src/app.html",
            "docker/stress-ng/build.sh",
        ):
            with self.subTest(path=path):
                self.assertFalse(left_out(path, self.patterns))


if __name__ == "__main__":
    unittest.main()
