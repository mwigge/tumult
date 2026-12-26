#!/usr/bin/env python3
"""Check that the images run on the newest stable distribution, with every
patch it has.

    scripts/check-distributions.py

It reads each Dockerfile and each compose file of the repository, and asks
endoflife.date and Docker Hub:

- an image built on Debian names the newest stable release, such as trixie;
- an image built on Alpine names the newest release and its newest patch;
- a Python, Node, PostgreSQL, Redis or MySQL still gets security fixes;
- an image pinned by a digest has the digest its tag has today, so the
  patches of the distribution are in. Such a pin names its tag too.

The release runs it before it builds, and .github/workflows/security.yml
each week. The release also scans each image and stops on a known flaw that
has a fix. It sends the names of public images and products, and nothing
else. Exits 1 with one line for each image to move, and 2 when it can not
ask.
"""

import datetime
import json
import re
import subprocess
import sys
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
EOL = "https://endoflife.date/api/{}.json"
TOKEN = (
    "https://auth.docker.io/token?service=registry.docker.io"
    "&scope=repository:{}:pull"
)
MANIFEST = "https://registry-1.docker.io/v2/{}/manifests/{}"
KINDS = ", ".join(
    (
        "application/vnd.oci.image.index.v1+json",
        "application/vnd.docker.distribution.manifest.list.v2+json",
        "application/vnd.oci.image.manifest.v1+json",
        "application/vnd.docker.distribution.manifest.v2+json",
    )
)
# The official image, and its product on endoflife.date.
PRODUCTS = {
    "node": "nodejs",
    "postgres": "postgresql",
    "python": "python",
    "redis": "redis",
    "mysql": "mysql",
}
REF = re.compile(
    r"(?P<name>[a-z0-9./_-]+?)(?::(?P<tag>[\w.-]+))?(?:@(?P<digest>sha256:[0-9a-f]{64}))?"
)
IN_FILE = re.compile(
    r"^\s*(?:FROM\s+|COPY\s+--from=|ARG\s+\w*IMAGE=|(?:-\s+)?image:\s*)[\"']?([^\s\"']+)",
    re.M,
)


def fetched(url: str) -> list[dict]:
    with urllib.request.urlopen(url, timeout=30) as answer:
        return json.load(answer)


def digest_today(name: str, tag: str) -> str:
    """The digest that a tag of Docker Hub names now."""
    repository = name if "/" in name else f"library/{name}"
    with urllib.request.urlopen(TOKEN.format(repository), timeout=30) as answer:
        token = json.load(answer)["token"]
    asked = urllib.request.Request(
        MANIFEST.format(repository, tag),
        headers={"Authorization": f"Bearer {token}", "Accept": KINDS},
        method="HEAD",
    )
    with urllib.request.urlopen(asked, timeout=30) as answer:
        return answer.headers["Docker-Content-Digest"]


def images(text: str) -> list[str]:
    """The images that a Dockerfile or a compose file names, without the
    stages and the names that a build fills in."""
    stages = set(re.findall(r"^FROM\s.*\sAS\s+(\S+)", text, re.M | re.I))
    found = [ref for ref in IN_FILE.findall(text) if "$" not in ref]
    return [ref for ref in found if ref not in stages]


def released(cycles: list[dict], today: datetime.date) -> list[dict]:
    """The cycles that are out, the newest first."""
    out = [row for row in cycles if row["releaseDate"] <= today.isoformat()]
    return sorted(out, key=lambda row: row["releaseDate"], reverse=True)


class Check:
    """The rules, with what the two services say given from outside."""

    def __init__(self, cycles, digest, today: datetime.date):
        self.cycles, self.digest, self.today = cycles, digest, today
        self.known: dict[str, list[dict]] = {}

    def of(self, product: str) -> list[dict]:
        if product not in self.known:
            self.known[product] = released(self.cycles(product), self.today)
        return self.known[product]

    def faults(self, ref: str) -> list[str]:
        """What is wrong with the base of one image."""
        parts = REF.fullmatch(ref)
        if parts is None:
            return [f"{ref} is no name of an image"]
        name, tag, digest = parts["name"], parts["tag"] or "", parts["digest"]
        found = [*self.debian(tag), *self.alpine(name, tag), *self.product(name, tag)]
        hub = "." not in name.split("/")[0]
        if digest and not tag:
            found.append(
                "name the tag beside the digest, so its patches can be checked"
            )
        elif digest and hub and (now := self.digest(name, tag)) != digest:
            found.append(f"the tag {tag} has newer patches: pin {now}")
        return found

    def debian(self, tag: str) -> list[str]:
        names = [row.get("codename", "").lower() for row in self.of("debian")]
        named = next((name for name in names if name and name in tag.split("-")), None)
        if named in (None, names[0]):
            return []
        return [f"{named} is not the newest stable Debian: move to {names[0]}"]

    def alpine(self, name: str, tag: str) -> list[str]:
        if name != "alpine":
            return []
        latest = self.of("alpine-linux")[0]["latest"]
        return [] if tag == latest else [f"the newest Alpine is {latest}"]

    def product(self, name: str, tag: str) -> list[str]:
        if name not in PRODUCTS or not tag[:1].isdigit():
            return []
        version = tag.split("-")[0]
        for row in self.of(PRODUCTS[name]):
            # A tag may name the cycle, a patch of it, or only its major.
            if f"{version}.".startswith(f"{row['cycle']}.") or row["cycle"].startswith(
                f"{version}."
            ):
                over = row["eol"]
                ended = (
                    over if isinstance(over, bool) else over <= self.today.isoformat()
                )
                return (
                    [f"{name} {row['cycle']} gets no security fixes"] if ended else []
                )
        return [f"endoflife.date knows no {name} {version}"]


def files() -> list[Path]:
    listed = subprocess.run(
        ["git", "ls-files", "*Dockerfile*", "*compose*.yml", "*compose*.yaml"],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=True,
    )
    return [ROOT / name for name in listed.stdout.split()]


def main() -> int:
    today = datetime.datetime.now(datetime.timezone.utc).date()
    check = Check(lambda product: fetched(EOL.format(product)), digest_today, today)
    where: dict[str, list[str]] = {}
    for path in files():
        for ref in images(path.read_text(encoding="utf-8")):
            where.setdefault(ref, []).append(str(path.relative_to(ROOT)))
    wrong = 0
    try:
        for ref, named in sorted(where.items()):
            for fault in check.faults(ref):
                wrong += 1
                print(f"{ref}: {fault} ({', '.join(sorted(set(named)))})")
    except (urllib.error.URLError, TimeoutError) as error:
        print(f"can not ask for the newest versions: {error}", file=sys.stderr)
        return 2
    if wrong:
        return 1
    print(f"Distributions checked: {len(where)} images, each on the newest one")
    return 0


if __name__ == "__main__":
    sys.exit(main())
