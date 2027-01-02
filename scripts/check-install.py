#!/usr/bin/env python3
"""Do the programs of a release start on the distributions we name?

    python3 scripts/check-install.py VERSION FOLDER_OF_THE_ARCHIVES [DISTRIBUTION ...]

In a clean container of each of Arch, Debian, Fedora, Rocky and Alpine it
does what a new user does: it unpacks the archives of `tumult` and `tumultd`,
asks each program for its version, makes the first experiment with `tumult
init` and runs it. The experiment needs no service, and the container has no
network.

The release runs it before it gives an image a tag or publishes a file, on
x86_64 and on ARM64. By hand, with the archives of a release that is out:

    gh release download v3.2.0 --pattern 'tumult*-linux-*' --dir archives
    python3 scripts/check-install.py 3.2.0 archives

It needs Docker, and checks the archives of the processor it runs on. The
images are in scripts/install-check/Dockerfile. A pull that fails is tried
again; a program that fails is not. Exits 1 and names each distribution and
step that failed, and 2 when it can not check.
"""

from __future__ import annotations

import platform
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

IMAGES = Path(__file__).with_name("install-check") / "Dockerfile"
# Each archive of a release, by processor, and the distributions it has to
# start on. The gnu build needs the glibc of its build machine or a newer
# one; Alpine has none. The musl build needs nothing.
GLIBC = ("Arch", "Debian", "Fedora", "Rocky")
BUILDS: dict[str, dict[str, tuple[str, ...]]] = {
    "x86_64": {
        "x86_64-unknown-linux-gnu": GLIBC,
        "x86_64-unknown-linux-musl": (*GLIBC, "Alpine"),
    },
    # Arch Linux has no image for ARM64.
    "aarch64": {
        "aarch64-unknown-linux-musl": ("Debian", "Fedora", "Rocky", "Alpine"),
    },
}
ARCHIVES = ("tumult", "tumultd")
# How often an image is asked for, and the seconds before the next try.
PULLS = 4
WAIT = 15
STEP = "== step: "
# What runs in the container. Each step says its name first, so the last name
# before the end is the step that failed.
STEPS = f"""set -eu
step() {{ echo "{STEP}$*"; }}
cd
for archive in {" ".join(ARCHIVES)}; do
    name="$archive-v$VERSION-$TARGET"
    step "unpack $name.tar.gz"
    tar xzf "/archives/$name.tar.gz"
    for program in "$archive" tumult-net-proxyd; do
        step "$program --version"
        said="$("./$name/$program" --version)" || {{ code=$?; echo "$said"; exit "$code"; }}
        if [ "$said" != "$program $VERSION" ]; then
            echo "it says: $said, and not: $program $VERSION"
            exit 1
        fi
    done
done
PATH="$PWD/tumult-v$VERSION-$TARGET:$PATH"
step "tumult init"
tumult init
step "tumult run experiment.toon"
tumult run experiment.toon
"""


def images() -> dict[str, str]:
    """The image of each distribution, by the name of the distribution."""
    text = IMAGES.read_text(encoding="utf-8")
    return {name: ref for ref, name in re.findall(r"^FROM (\S+) AS (\S+)$", text, re.M)}


def streamed(command: list[str]) -> tuple[int, list[str]]:
    """Run `command` and show what it says as it comes; give its exit code
    and its lines."""
    lines = []
    with subprocess.Popen(
        command,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        errors="replace",
    ) as process:
        for line in process.stdout:
            print(f"  {line.rstrip()}", flush=True)
            lines.append(line.rstrip())
    return process.returncode, lines


def failure(step: str, lines: list[str]) -> str:
    """The step that failed, and the last thing it said."""
    said = [line for line in lines if line.strip()]
    return f"failed at: {step}\n  {said[-1] if said else 'it said nothing'}"


def pulled(image: str) -> str | None:
    """Get `image`, and try again on a slow network; what failed, or None."""
    for left in reversed(range(PULLS)):
        code, lines = streamed(["docker", "pull", "--quiet", image])
        if code == 0:
            return None
        if left:
            print(f"  The pull failed. Next try in {WAIT} seconds.", flush=True)
            time.sleep(WAIT)
    return failure(f"docker pull {image}", lines)


def started(image: str, target: str, version: str, archives: Path) -> str | None:
    """Do the steps in a new container of `image`; what failed, or None."""
    code, lines = streamed(
        ["docker", "run", "--rm", "--network", "none", "--pull", "never"]
        + ["--volume", f"{archives}:/archives:ro"]
        + ["--env", f"VERSION={version}", "--env", f"TARGET={target}"]
        + [image, "sh", "-c", STEPS]
    )
    if code == 0:
        return None
    step, said = "start the container", []
    for line in lines:
        if line.startswith(STEP):
            step, said = line.removeprefix(STEP), []
        else:
            said.append(line)
    return failure(step, said)


def checked(
    wanted: list[str], builds: dict[str, tuple[str, ...]], version: str, archives: Path
) -> list[str]:
    """Check each wanted distribution; one line for each result."""
    results = []
    for name, image in images().items():
        if name not in wanted:
            continue
        targets = [target for target, runs_on in builds.items() if name in runs_on]
        if not targets:
            results.append(f"– {name}: not checked, it has no image for this processor")
            continue
        print(f"{name}: {image}", flush=True)
        if fault := pulled(image):
            results.append(f"✗ {name}: {fault}")
            continue
        for target in targets:
            what = f"{name}, {target.rsplit('-', 1)[1]}"
            print(f"{what}:", flush=True)
            fault = started(image, target, version, archives)
            results.append(f"✗ {what}: {fault}" if fault else f"✓ {what}")
    return results


def main(argv: list[str]) -> int:
    if len(argv) < 3:
        print(__doc__, file=sys.stderr)
        return 2
    version, archives = argv[1].removeprefix("v"), Path(argv[2]).resolve()
    wanted = [name.capitalize() for name in argv[3:]] or list(images())
    if unknown := sorted(set(wanted) - set(images())):
        known = ", ".join(images())
        print(f"No distribution {', '.join(unknown)}. Name one of: {known}.")
        return 2
    builds = BUILDS.get(platform.machine())
    if builds is None:
        print(f"A release has no programs for {platform.machine()}.")
        return 2
    needed = [target for target, runs_on in builds.items() if {*runs_on} & {*wanted}]
    names = [f"{a}-v{version}-{target}.tar.gz" for target in needed for a in ARCHIVES]
    if missing := [name for name in names if not (archives / name).is_file()]:
        print(f"{archives} has no {', '.join(missing)}. Download or build them first.")
        return 2
    if shutil.which("docker") is None:
        print("This check runs each distribution in Docker. Install Docker first.")
        return 2
    results = checked(wanted, builds, version, archives)
    print("\n".join(["", f"Tumult {version} on {platform.machine()}:", *results]))
    if any(line.startswith("✗") for line in results):
        print("Do not publish this release: a user of that distribution can not start.")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
