#!/usr/bin/env python3
"""The checks of scripts/proof/images/proof.sh.

Prints one line per check, `ok   ` or `FAIL `, and exits 1 when a check
fails.

    python3 scripts/proof/images/check.py https LOG...
    python3 scripts/proof/images/check.py pull --log LOG --version V --clone DIR

https  each build log fetched its packages, and every fetch of apt went
       over HTTPS: Debian, and the PostgreSQL repository in the log of the
       image tumult
pull   make demo of a clean clone at the tag of its version pulled the
       images of that release, built only the others, and the stack runs
       the images it pulled
"""

import argparse
import re
import subprocess
import sys
import urllib.error
import urllib.request
from collections import Counter
from pathlib import Path
from urllib.parse import urlsplit

# A line of apt about one source, as BuildKit prints the output of a RUN:
# `#9 2.345 Get:1 https://deb.debian.org/debian bookworm InRelease [151 kB]`.
FETCH = re.compile(r"\b(?:Get|Hit|Ign|Err):\d+ (\S+://\S+)")
REGISTRY = "ghcr.io/mwigge"
# Each image of a release and the name the compose files give it.
NAMES = {
    "tumult": "tumult",
    "tumultd": "tumult-kronika:latest",
    "tumult-mcp": "tumult-mcp:demo",
}
# The service that runs each image of a release.
SERVICES = {"tumultd": "tumultd", "tumult-mcp": "tumult-mcp"}


class Report:
    def __init__(self):
        self.failed = 0

    def line(self, ok, text):
        print(("ok   " if ok else "FAIL ") + text, flush=True)
        if not ok:
            self.failed += 1
        return ok


def docker(*args):
    """The output of a docker command, or None when it fails."""
    done = subprocess.run(
        ["docker", *args], capture_output=True, text=True, timeout=120, check=False
    )
    return done.stdout.strip() if done.returncode == 0 else None


def check_https(report, logs):
    for log in logs:
        name = Path(log).name
        urls = FETCH.findall(Path(log).read_text(errors="replace"))
        if not report.line(bool(urls), f"{name}: apt fetched its sources"):
            continue
        plain = sorted({url for url in urls if not url.startswith("https://")})
        report.line(
            not plain,
            f"{name}: no fetch over plain HTTP" + (f": {plain}" if plain else ""),
        )
        hosts = Counter(urlsplit(url).netloc for url in urls)
        print(
            f"     {name}: " + ", ".join(f"{h} {n}" for h, n in sorted(hosts.items()))
        )
        if "-tumult-run" in name:
            report.line(
                "apt.postgresql.org" in hosts,
                f"{name}: the PostgreSQL repository is read over HTTPS",
            )


def image_id(name):
    return docker("image", "inspect", "--format", "{{.Id}}", name)


def container_image(service):
    found = docker(
        "ps",
        "-q",
        "--filter",
        "label=com.docker.compose.project=tumult-demo",
        "--filter",
        f"label=com.docker.compose.service={service}",
    )
    if not found:
        return None
    return docker("inspect", "--format", "{{.Image}}", found.split()[0])


def env_value(clone, key):
    found = re.findall(rf"^{key}=(.*)$", (Path(clone) / ".env").read_text(), re.M)
    return found[-1] if found else ""


def check_pull(report, log, version, clone):
    text = Path(log).read_text(errors="replace")
    report.line(
        f"Pulling the images of release {version}: tumult, tumultd and tumult-mcp."
        in text,
        f"make demo said it pulls the images of release {version}",
    )
    report.line(
        "Building the images that no release has" in text
        and "Building every image of the demo stack" not in text,
        "make demo built only the images that no release has",
    )
    arch = docker("version", "--format", "{{.Server.Arch}}")
    for image, local in NAMES.items():
        published = image_id(f"{REGISTRY}/{image}:{version}")
        report.line(
            published is not None and published == image_id(local),
            f"{local} is the image {REGISTRY}/{image}:{version}",
        )
        built_for = docker("image", "inspect", "--format", "{{.Architecture}}", local)
        report.line(
            built_for == arch,
            f"{local} is for {built_for}, the Docker of this machine is {arch}",
        )
        service = SERVICES.get(image)
        if service:
            report.line(
                published is not None and container_image(service) == published,
                f"the service {service} runs the image of the release",
            )
    port = env_value(clone, "KRONIKA_HOST_HTTP_PORT") or "14318"
    try:
        with urllib.request.urlopen(f"http://127.0.0.1:{port}/", timeout=10) as answer:
            status = answer.status
    except urllib.error.HTTPError as error:
        status = error.code
    except OSError:
        status = 0
    report.line(status == 200, f"Krönika answers on 127.0.0.1:{port} (HTTP {status})")


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parts = parser.add_subparsers(dest="part", required=True)
    https = parts.add_parser("https")
    https.add_argument("logs", nargs="+")
    pull = parts.add_parser("pull")
    pull.add_argument("--log", required=True)
    pull.add_argument("--version", required=True)
    pull.add_argument("--clone", required=True)
    args = parser.parse_args(argv)
    report = Report()
    if args.part == "https":
        check_https(report, args.logs)
    else:
        check_pull(report, args.log, args.version, args.clone)
    print("PASS" if report.failed == 0 else f"FAIL: {report.failed} checks failed")
    return 1 if report.failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
