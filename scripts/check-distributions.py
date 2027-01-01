#!/usr/bin/env python3
"""Check that the images run on the newest stable distribution, with every
patch it has.

    scripts/check-distributions.py

It reads each Dockerfile and each compose file of the repository, and asks
endoflife.date and Docker Hub:

- an image built on Debian names the newest stable release, such as trixie;
- an image built on Alpine, Fedora or Rocky Linux names the newest release and
  its newest patch;
- an image of Arch Linux, which has no releases, names a day of the last 30;
- a Python, Node, PostgreSQL, Redis, MySQL, ClickHouse or Grafana still gets
  security fixes;
- an image of the observability stacks (SigNoz, the collectors, Grafana,
  Tempo, Mimir, Loki, Jaeger) is not older than a stable version that has been
  out for 30 days. SigNoz has a new version each week, so the newest one of
  this morning stops no release;
- an image pinned by a digest has the digest its tag has today, so the
  patches of the distribution are in. Such a pin names its tag too.

The release runs it before it builds, and .github/workflows/security.yml
each week. The release also scans each image and stops on a known flaw that
has a fix. It sends the names of public images and products, and nothing
else. Exits 1 with one line for each image to move, and 2 when it cannot
ask.
"""

import datetime
import json
import re
import subprocess
import sys
import urllib.error
import urllib.parse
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
    "clickhouse/clickhouse-server": "clickhouse",
    "grafana/grafana": "grafana",
}
# The distribution whose image names the newest release, and its product.
NEWEST = {
    "alpine": ("Alpine", "alpine-linux"),
    "fedora": ("Fedora", "fedora"),
    "rockylinux/rockylinux": ("Rocky Linux", "rocky-linux"),
}
# The images that follow the newest stable version, and how many days an
# image may stay behind it.
FOLLOWED = {
    "grafana/grafana",
    "grafana/loki",
    "grafana/mimir",
    "grafana/tempo",
    "jaegertracing/jaeger",
    "otel/opentelemetry-collector-contrib",
    "signoz/signoz-community",
    "signoz/signoz-otel-collector",
}
DAYS = 30
ARCH = re.compile(r"base-(\d{8})\.\d+\.\d+")
STABLE = re.compile(r"v?(\d+)\.(\d+)\.(\d+)")
TAGS = "https://registry-1.docker.io/v2/{}/tags/list?n=10000"
TAG = "https://hub.docker.com/v2/repositories/{}/tags/{}"
REF = re.compile(
    r"(?P<name>[a-z0-9./_-]+?)(?::(?P<tag>[\w.-]+))?(?:@(?P<digest>sha256:[0-9a-f]{64}))?"
)
IN_FILE = re.compile(
    r"^\s*(?:FROM\s+|COPY\s+--from=|ARG\s+\w*IMAGE=|(?:-\s+)?image:\s*)[\"']?([^\s\"']+)",
    re.M,
)


def fetched(url: str):
    with urllib.request.urlopen(url, timeout=30) as answer:
        return json.load(answer)


def token_for(repository: str) -> str:
    with urllib.request.urlopen(TOKEN.format(repository), timeout=30) as answer:
        return json.load(answer)["token"]


def tags_today(name: str) -> list[str]:
    """Every tag that Docker Hub has for an image, page by page."""
    headers = {"Authorization": f"Bearer {token_for(name)}"}
    url, found = TAGS.format(name), []
    while url:
        asked = urllib.request.Request(url, headers=headers)
        with urllib.request.urlopen(asked, timeout=30) as answer:
            found += json.load(answer)["tags"]
            more = re.search(r"<([^>]+)>", answer.headers.get("Link") or "")
        url = urllib.parse.urljoin(url, more[1]) if more else ""
    return found


def tag_day(name: str, tag: str) -> str:
    """The day a tag of Docker Hub last got an image, as 2026-12-27."""
    return fetched(TAG.format(name, tag))["last_updated"][:10]


def digest_today(name: str, tag: str) -> str:
    """The digest that a tag of Docker Hub names now."""
    repository = name if "/" in name else f"library/{name}"
    token = token_for(repository)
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
    """The rules, with what the services say given from outside: the
    cycles of a product, the digest of a tag, the tags of an image, and the
    day of a tag."""

    def __init__(self, cycles, digest, today: datetime.date, tags, day):
        self.cycles, self.digest, self.today = cycles, digest, today
        self.tags, self.day = tags, day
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
        found = [
            *self.debian(tag),
            *self.newest(name, tag),
            *self.arch(name, tag),
            *self.product(name, tag),
            *self.followed(name, tag),
        ]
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

    def newest(self, name: str, tag: str) -> list[str]:
        if name not in NEWEST:
            return []
        title, product = NEWEST[name]
        latest = self.of(product)[0]["latest"]
        return [] if tag == latest else [f"the newest {title} is {latest}"]

    def arch(self, name: str, tag: str) -> list[str]:
        """Arch has no releases: its image is made new each week."""
        if name != "archlinux":
            return []
        ours = ARCH.fullmatch(tag)
        if ours is None:
            return ["name a day, such as base-20261227.0.654923"]
        limit = self.today - datetime.timedelta(days=DAYS)
        if ours[1] >= limit.strftime("%Y%m%d"):
            return []
        latest = max(filter(ARCH.fullmatch, self.tags("library/archlinux")))
        return [f"behind for more than {DAYS} days: the newest is {latest}"]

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

    def followed(self, name: str, tag: str) -> list[str]:
        """Whether an image is behind a stable version that has been out for
        more than DAYS days."""
        if name not in FOLLOWED:
            return []
        ours = STABLE.fullmatch(tag)
        if ours is None:
            return ["name a stable version, such as 3.1.2"]
        mine = tuple(map(int, ours.groups()))
        newer = sorted(
            (tuple(map(int, found.groups())), other)
            for other in self.tags(name)
            if (found := STABLE.fullmatch(other))
        )
        newer = [other for version, other in newer if version > mine]
        if not newer:
            return []
        limit = (self.today - datetime.timedelta(days=DAYS)).isoformat()
        # The first version after ours says how long we are behind.
        if self.day(name, newer[0]) >= limit:
            return []
        return [f"behind for more than {DAYS} days: the newest is {newer[-1]}"]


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
    check = Check(
        lambda product: fetched(EOL.format(product)),
        digest_today,
        today,
        tags_today,
        tag_day,
    )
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
        print(f"cannot ask for the newest versions: {error}", file=sys.stderr)
        return 2
    if wrong:
        return 1
    print(f"Distributions checked: {len(where)} images, each on the newest one")
    return 0


if __name__ == "__main__":
    sys.exit(main())
