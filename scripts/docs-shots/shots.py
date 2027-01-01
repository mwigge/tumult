#!/usr/bin/env python3
"""The list of the docs pictures: check it, print it, and put the pictures
in the docs. shots.json holds the list, README.md says what an entry holds.

A picture is one of three things, told from the docs and not kept by hand:

  to come  the docs ask for it in a comment
           `<!-- Screenshot to come: <file>, <what it shows>. -->`
  old      the file is there, and its entry says in `old` why it no longer
           shows what the page does
  right    the file is there and still right

Usage: shots.py check               every rule on the list, with no stack
       shots.py list                the list as a markdown table
       shots.py count               how many of each
       shots.py specs               the specs of the mocked pictures to take
       shots.py pick FROM TO        keep the mocked pictures of the list
       shots.py put DIR             put the pictures of DIR into the docs
"""

from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
import sys
from collections import Counter
from collections.abc import Iterator
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
LIST = HERE / "shots.json"
FOLDER = "docs/images/3.0/screenshots"
FOLDERS = re.compile(r"docs/images/3\.[\d.]+/screenshots/[\w.-]+\.png")
# Changes of 3.1.2 that other units still make and that some pictures show:
# who may approve a run, and the words of errors, refusals and hints.
WAITS = ("self-approval", "words")
TAKERS = ("page", "terminal", "proof", "mock")
STACKS = ("docs", "mock", "demo")
COMMENT = re.compile(r"<!--\s*Screenshot to come:\s*(.*?)\s*-->", re.S)
ASKED = re.compile(r"(\S+\.png),\s+(.*)", re.S)
MARKDOWN_IMAGE = re.compile(r"!\[([^\]]*)\]\(\s*([^)\s]+\.png)\s*\)")
HTML_IMAGE = re.compile(r"""\bsrc\s*=\s*(["'])([^"']+\.png)\1""")
# The labs that the shell serves, by the first part of their path.
LAB_PAGES = {
    "": "labs/kit/labkit/web",
    "tour": "labs/engine/tour/web",
    "chaos": "chaos-lab/web",
    "perf": "perf-lab/perflab/web",
    "dr": "dr-lab/drlab/web",
    "resilience": "resilience-lab/reslab/web",
}
# Where a text of a selector may come from: the pages, the lessons, the data
# of the pictures and the demo, and what the daemon says.
SOURCES = (
    ("web/src", (".svelte", ".ts")),
    ("labs", (".html", ".js", ".py", ".json")),
    ("chaos-lab", (".html", ".js", ".py", ".json")),
    ("perf-lab", (".html", ".js", ".py", ".json", ".yaml", ".toon")),
    ("dr-lab", (".html", ".js", ".py", ".json", ".toon")),
    ("resilience-lab", (".html", ".js", ".py", ".json", ".toon")),
    ("demo", (".toon", ".json", ".yaml", ".sh", ".toml")),
    ("scripts/docs-shots", (".py", ".toon")),
    ("docker", (".yml", ".toon")),
    ("tumult-core/src", (".rs",)),
    ("tumult-exec/src", (".rs",)),
    ("tumult-api/src", (".rs",)),
    ("tumult-api/templates", (".html",)),
    ("tumult-compliance/src", (".rs", ".json", ".html")),
    ("tumult-intelligence/src", (".rs",)),
    ("tumult-report", (".rs", ".html")),
    ("tumult-otel/src", (".rs",)),
    ("plugins", (".toon",)),
)


def load() -> dict:
    return json.loads(LIST.read_text(encoding="utf-8"))


def save(whole: dict) -> None:
    text = json.dumps(whole, indent=1, ensure_ascii=False)
    LIST.write_text(text + "\n", encoding="utf-8")


def file_of(shot: dict) -> str:
    """The path of the picture in the repository."""
    return shot.get("file_in_docs") or f"{FOLDER}/{shot['name']}.png"


def groups(stack: str) -> list[dict]:
    return [group for group in load()["groups"] if group["stack"] == stack]


# --- What the docs say ------------------------------------------------------


def pages() -> Iterator[tuple[str, str]]:
    """Every page of the repository that may show a picture, with its text."""
    listed = subprocess.run(
        ["git", "-C", str(ROOT), "ls-files", "-z", "--", "*.md", "*.html"],
        capture_output=True,
        check=True,
    ).stdout.decode()
    for name in filter(None, listed.split("\0")):
        path = ROOT / name
        if path.is_file() and path.parent != HERE:
            yield name, path.read_text(encoding="utf-8")


def asked(text: str) -> list[tuple[str, str]]:
    """Each comment of a page that asks for a picture: the file and what it
    shows. The file is empty for a comment that names none."""
    found = []
    for body in COMMENT.findall(text):
        match = ASKED.fullmatch(body)
        words = " ".join((match[2] if match else body).split())
        found.append((match[1] if match else "", words.rstrip(".")))
    return found


def shown(page: str, text: str) -> list[tuple[str, str]]:
    """Each picture a page shows: the file and its alt text."""
    text = COMMENT.sub("", text)
    found = [(target, alt) for alt, target in MARKDOWN_IMAGE.findall(text)]
    found += [(target, "") for _, target in HTML_IMAGE.findall(text)]
    folder = os.path.dirname(page)
    return [
        (os.path.normpath(os.path.join(folder, target)), alt)
        for target, alt in found
        if "://" not in target and "{{" not in target
    ]


def uses() -> dict[str, dict]:
    """By picture: the pages that ask for it and the ones that show it, and
    the text that says what it shows."""
    found: dict[str, dict] = {}
    for page, text in pages():
        for kind, pairs in (("asked", asked(text)), ("shown", shown(page, text))):
            for file, words in pairs:
                use = found.setdefault(file, {"asked": [], "shown": [], "alt": ""})
                use[kind].append(page)
                use["alt"] = use["alt"] or words
    return found


def state(shot: dict) -> str:
    if not (ROOT / file_of(shot)).is_file():
        return "to come"
    return "old" if shot.get("old") else "right"


# --- What to take -----------------------------------------------------------


def wanted(stack: str, names: list[str] | None = None) -> list[dict]:
    """The entries of a stack to take, in order: the named ones, else those
    that are not right, else (DOCS_SHOTS_ALL=1) every one. An entry brings
    the ones it comes after."""
    whole = load()
    here = {group["name"] for group in whole["groups"] if group["stack"] == stack}
    entries = [shot for shot in whole["shots"] if shot["group"] in here]
    known = {shot["name"]: shot for shot in entries}
    missing = [name for name in names or [] if name not in known]
    if missing:
        raise SystemExit(f"not in the list of the stack {stack}: {' '.join(missing)}")
    waits = os.environ.get("DOCS_SHOTS_WAITING", "take")
    if waits not in ("take", "skip", "only"):
        raise SystemExit("DOCS_SHOTS_WAITING is take, skip or only")
    # Once the change is there, a picture that was right may be old.
    every = os.environ.get("DOCS_SHOTS_ALL") == "1" or waits == "only"
    if not names and waits != "take":
        known_here = {
            name: shot
            for name, shot in known.items()
            if bool(shot.get("depends")) == (waits == "only")
        }
    else:
        known_here = known
    take = {
        name
        for name, shot in known_here.items()
        if (name in names if names else every or state(shot) != "right")
    }
    for name in list(take):
        while name := known[name].get("after"):
            take.add(name)
    return [shot for shot in entries if shot["name"] in take]


def take(work: Path, out: str, entries: list[dict]) -> int:
    """Take the pages and the terminals of `entries` with shoot.mjs. 1 when a
    picture failed."""
    names = [s["name"] for s in entries if s.get("by") in (None, "page", "terminal")]
    if not names:
        return 0
    command = ["node", str(HERE / "shoot.mjs"), str(work), str(out), *names]
    return int(subprocess.run(command, check=False).returncode != 0)


def pick(entries: list[dict], raw: Path, out: Path) -> int:
    """Copy the pictures of `entries` that a walk or a spec left in `raw` to
    `out`; how many are not there."""
    missing = 0
    for shot in entries:
        for end in ("png", "failed.png"):
            source = raw / f"{shot['name']}.{end}"
            if source.is_file():
                shutil.copy(source, out / source.name)
        if (raw / f"{shot['name']}.png").is_file():
            sys.stdout.write(f"   shot: {shot['name']}\n")
            continue
        sys.stdout.write(f"   FAIL: {shot['name']}: its walk took no picture\n")
        missing += 1
    return missing


# --- The check --------------------------------------------------------------


def corpus() -> str:
    """The text of every source, with each run of white space as one space."""
    texts = []
    for folder, suffixes in SOURCES:
        for path in sorted((ROOT / folder).rglob("*")):
            if path.suffix in suffixes and "node_modules" not in path.parts:
                texts.append(path.read_text(encoding="utf-8", errors="replace"))
    return re.sub(r"\s+", " ", "\n".join(texts))


def atoms(selector: str) -> tuple[list[str], list[str], list[str]]:
    """The ids, the test ids and the texts that a selector needs."""
    ids = re.findall(
        r"(?<![\w&\"'(])#([A-Za-z][\w-]*)", re.sub(r'"[^"]*"', "", selector)
    )
    test_ids = re.findall(r"data-testid=\"?([\w-]+)", selector)
    texts = re.findall(r':(?:has-text|text-is|text)\("([^"]+)"\)', selector)
    texts += re.findall(
        r'\[(?:aria-label|placeholder|name|value)[~^*]?="([^"]+)"', selector
    )
    if selector.startswith("text=") and not selector.startswith("text=/"):
        texts.append(selector.removeprefix("text="))
    return ids, test_ids, texts


def selectors(shot: dict) -> Iterator[str]:
    for step in shot.get("steps", []):
        for key in (
            "click",
            "check",
            "approve",
            "waitFor",
            "mask",
            "scrollTo",
            "scrollIn",
        ):
            if key in step:
                yield step[key]
        for key in ("fill", "select"):
            if key in step:
                yield step[key][0]
    if shot.get("by") != "terminal":
        yield from shot.get("shows", [])
    if shot.get("crop"):
        yield shot["crop"]


def selector_faults(shot: dict, source: str) -> Iterator[str]:
    """What a selector of `shot` names that no source has. `made` lists the
    texts that the page puts together from its data."""
    made = shot.get("made", [])
    for selector in selectors(shot):
        ids, test_ids, texts = atoms(selector)
        for name in ids:
            if f'id="{name}"' not in source:
                yield f"no page has the id {name}"
        for name in test_ids:
            if f'data-testid="{name}"' not in source:
                yield f"no page has the test id {name}"
        for text in texts:
            if text not in source and text not in made:
                yield f"no source has the text {text!r}"


def route_fault(shot: dict) -> str | None:
    """Why the route of `shot` is none of the pages, or None."""
    path = shot["route"].split("?", 1)[0].split("#", 1)[0]
    if shot.get("base") == "labs":
        lab = path.strip("/")
        return None if lab in LAB_PAGES else f"no lab at {path}"
    if path.startswith("/api/"):
        return None
    folder = ROOT / "web/src/routes"
    for part in filter(None, path.split("/")):
        if (folder / part).is_dir():
            folder = folder / part
            continue
        named = [entry for entry in folder.iterdir() if entry.name.startswith("[")]
        if not named:
            return f"web/src/routes has no page for {path}"
        folder = named[0]
    return None if (folder / "+page.svelte").is_file() else f"no page at {path}"


def id_faults(shot: dict) -> Iterator[str]:
    """The `{key}` of an entry that no data step sets."""
    source = "".join(
        (HERE / name).read_text(encoding="utf-8") for name in ("data.py", "demo.py")
    )
    for key in re.findall(
        r"\{([a-z._-]+)\}", json.dumps([shot.get("route"), shot.get("steps")])
    ):
        if f'"{key}"' not in source:
            yield f"no data step sets the id {key}"


def taken_by_fault(shot: dict) -> str | None:
    """Why the script of `shot` does not take a picture of its name."""
    script = ROOT / shot["script"]
    if not script.is_file():
        return f"{shot['script']} is not there"
    source = script.read_text(encoding="utf-8")
    if f"{shot['name']}.png" in source:
        return None
    # A walk that names its pictures from their parts.
    if shot.get("part") and f'"{shot["part"]}"' in source:
        return None
    # A name put together from literals of the script: f"dr-{name}-after.png",
    # or the start of a name and its end, with one of them an f-string.
    literals = re.findall(r"""["']([\w{}.-]+)["']""", source)
    patterns = {
        re.sub(r"\\\{.*?\\\}", r"[\\w-]+", re.escape(literal))
        for literal in literals
        if re.sub(r"\{.*?\}|\.png", "", literal)
    }
    name = shot["name"]
    whole = {pattern.removesuffix(r"\.png") for pattern in patterns}
    if any(re.fullmatch(pattern, name) for pattern in whole if pattern):
        return None
    for cut in range(1, len(name)):
        start, end = name[:cut], name[cut:]
        if end.startswith("-") and f'"{end}"' in source:
            if any(re.fullmatch(pattern, start) for pattern in whole if pattern):
                return None
    return f"{shot['script']} takes no {shot['name']}.png"


def command_faults(shot: dict) -> Iterator[str]:
    """The repository files that a terminal picture names and that are gone."""
    if not shot.get("run"):
        yield "it runs no command"
    top = {entry.name for entry in ROOT.iterdir() if entry.is_dir()}
    for command in shot.get("run", []):
        for word in re.findall(r"[\w./-]+", command):
            if (
                "/" in word
                and word.split("/", 1)[0] in top
                and not (ROOT / word).exists()
            ):
                yield f"no file {word}"


def entry_faults(shot: dict, source: str) -> Iterator[str]:
    by = shot.get("by", "page")
    if by not in TAKERS:
        yield f"unknown taker {by}"
    if by == "page" and sum(key in shot for key in ("route", "file", "after")) != 1:
        yield "it needs one of route, file and after"
    if by == "page" and not shot.get("shows"):
        yield "nothing says what the picture must show"
    if "route" in shot:
        fault = route_fault(shot)
        if fault:
            yield fault
    # An old picture can stay for the page of an old release, and then nothing takes it.
    if by in ("proof", "mock") and not shot.get("old"):
        fault = taken_by_fault(shot)
        if fault:
            yield fault
    if by == "terminal":
        yield from command_faults(shot)
    for unit in shot.get("depends", []):
        if unit not in WAITS:
            yield f"it depends on {unit}, which is none of {', '.join(WAITS)}"
    yield from id_faults(shot)
    yield from selector_faults(shot, source)


def walk_faults(whole: dict) -> Iterator[tuple[str, str]]:
    """A picture of a walk that demo.py does not start in its group."""
    source = (HERE / "demo.py").read_text(encoding="utf-8")
    for shot in whole["shots"]:
        if shot.get("by") != "proof":
            continue
        if f'"{shot["group"]}": "{shot["script"]}"' not in source:
            yield shot["name"], f"demo.py does not run {shot['script']} for its group"


def order_faults(whole: dict) -> Iterator[tuple[str, str]]:
    names = Counter(shot["name"] for shot in whole["shots"])
    files = Counter(file_of(shot) for shot in whole["shots"])
    known = {group["name"]: group for group in whole["groups"]}
    for name, count in names.items():
        if count > 1:
            yield name, "two entries have this name"
    for file, count in files.items():
        if count > 1:
            yield file, "two entries write this file"
    for group in whole["groups"]:
        if group["stack"] not in STACKS:
            yield group["name"], f"unknown stack {group['stack']}"
    seen: dict[str, str] = {}
    for shot in whole["shots"]:
        if shot["group"] not in known:
            yield shot["name"], f"unknown group {shot['group']}"
        after = shot.get("after")
        if after and seen.get(after) != shot["group"]:
            yield shot["name"], f"{after} is not before it in its group"
        seen[shot["name"]] = shot["group"]


def docs_faults(whole: dict) -> Iterator[tuple[str, str]]:
    """What the docs and the list do not agree on."""
    listed = {file_of(shot): shot for shot in whole["shots"]}
    used = uses()
    for file, use in used.items():
        if use["asked"] and not FOLDERS.fullmatch(file):
            yield use["asked"][
                0
            ], f"a comment asks for a picture and names no file: {use['alt']}"
        elif use["asked"] and file not in listed:
            yield use["asked"][0], f"no entry for {file}"
    for path in sorted((ROOT / "docs/images").glob("3.*/screenshots/*.png")):
        if str(path.relative_to(ROOT)) not in listed:
            yield str(path.relative_to(ROOT)), "no entry for this picture"
    for file, shot in listed.items():
        if file not in used:
            yield shot["name"], "no page asks for it or shows it"


def faults() -> list[tuple[str, str]]:
    whole = load()
    source = corpus()
    found = [*order_faults(whole), *walk_faults(whole), *docs_faults(whole)]
    for shot in whole["shots"]:
        found += [(shot["name"], fault) for fault in entry_faults(shot, source)]
    return found


def counts() -> str:
    whole = load()
    states = Counter(state(shot) for shot in whole["shots"])
    places = sum(len(asked(text)) for _, text in pages())
    return (
        f"{len(whole['shots'])} pictures: {states['to come']} to come in {places}"
        f" places, {states['old']} old, {states['right']} right"
    )


def check() -> int:
    found = faults()
    for name, fault in found:
        sys.stdout.write(f"{name}: {fault}\n")
    sys.stdout.write(f"{counts()}, {len(found)} faults\n")
    return int(bool(found))


# --- The docs ---------------------------------------------------------------


def alt_text(words: str) -> str:
    """The words of a comment as the text of an image."""
    words = words.replace("[", "(").replace("]", ")")
    command = words.startswith(("tumult ", "make "))
    return words if command else words[:1].upper() + words[1:]


def put_page(page: str, text: str, there: set[str]) -> str:
    """The page with each comment whose picture is there as the picture."""

    def image(match: re.Match) -> str:
        [(file, words)] = asked(match[0])
        if file not in there:
            return match[0]
        target = os.path.relpath(file, os.path.dirname(page) or ".")
        return f"![{alt_text(words)}]({target})"

    return COMMENT.sub(image, text)


def put(taken: Path) -> int:
    """Copy each taken picture to its place, turn its comments into images,
    and take the mark `old` off its entry."""
    whole = load()
    there = set()
    for shot in whole["shots"]:
        source = taken / f"{shot['name']}.png"
        if source.is_file():
            target = ROOT / file_of(shot)
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(source, target)
            shot.pop("old", None)
            there.add(file_of(shot))
    save(whole)
    changed = []
    for page, text in list(pages()):
        fresh = put_page(page, text, there)
        if fresh != text:
            (ROOT / page).write_text(fresh, encoding="utf-8")
            changed.append(page)
    sys.stdout.write(f"{len(there)} pictures put, {len(changed)} pages changed\n")
    left = [shot["name"] for shot in whole["shots"] if state(shot) != "right"]
    if left:
        sys.stdout.write(f"{len(left)} still to take: {' '.join(left)}\n")
    status = 0
    for script in ("check-docs.py", "check-images.py"):
        command = [sys.executable, "-B", str(ROOT / "scripts" / script)]
        status = status or subprocess.run(command, cwd=ROOT, check=False).returncode
    return status or check()


def table() -> str:
    """The whole list, one row a picture."""
    whole = load()
    used = uses()
    known = {group["name"]: group for group in whole["groups"]}
    rows = [
        "| Picture | State | Pages | Address or command | User | Theme, height | Group | What it shows |",
        "|---|---|---|---|---|---|---|---|",
    ]
    for shot in whole["shots"]:
        use = used.get(file_of(shot), {"asked": [], "shown": [], "alt": ""})
        where = shot.get("route") or shot.get("file") or shot.get("script")
        where = where or (f"after {shot['after']}" if "after" in shot else "")
        where = "; ".join(shot.get("run", [])) or where
        inside = shot.get("base") or shot.get("file") or shot.get("by") == "terminal"
        user = shot.get("user", "none" if inside else "admin")
        look = f"{shot.get('theme', 'light')}, {shot.get('height', 900)}"
        cells = (
            file_of(shot).removeprefix("docs/images/"),
            state(shot)
            + (f": {shot['old']}" if shot.get("old") else "")
            + (
                f" (waits for {', '.join(shot['depends'])})"
                if "depends" in shot
                else ""
            ),
            ", ".join(sorted({*use["asked"], *use["shown"]})),
            f"`{where}`",
            user,
            look,
            f"{shot['group']} ({known[shot['group']]['stack']})",
            use["alt"],
        )
        rows.append(
            "| " + " | ".join(cell.replace("|", "\\|") for cell in cells) + " |"
        )
    return "\n".join(rows)


def specs() -> list[str]:
    found = {Path(s["script"]).name for s in wanted("mock")}
    return sorted(found)


def main() -> int:
    what, *rest = sys.argv[1:] or ["help"]
    if what == "check":
        return check()
    if what == "put" and len(rest) == 1:
        return put(Path(rest[0]))
    if what == "pick" and len(rest) == 2:
        return int(pick(wanted("mock"), Path(rest[0]), Path(rest[1])) > 0)
    said = {"list": table, "count": counts, "specs": lambda: "\n".join(specs())}
    if what not in said:
        sys.stderr.write(__doc__)
        return 2
    text = said[what]()
    if text:
        sys.stdout.write(f"{text}\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
