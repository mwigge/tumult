#!/usr/bin/env python3
"""Check that the lake column reference matches the schema of the lake.

The schema is the kept catalog of a fresh lake,
tumult-lake/tests/golden/catalog.txt. A Rust test (tests/lake_shapes.rs)
keeps that file equal to what a new lake holds, so a schema change that
does not write it again fails there first.

The reference is the pages in docs/reference/lake/. Each table and view
has a section headed with its name in backticks and a table of its
columns: name, type, whether it takes NULL, meaning and example. The
check fails on:

  missing-table   a table or view of the schema with no section
  unknown-table   a section for a table or view the schema does not have
  twice           a table or view with a section on two pages
  missing-column  a column of the schema that its section does not list
  unknown-column  a column in a section that the schema does not have
  type-differs    a column whose type on the page is not its type
  stale           a page that is not what --write makes of it now

The meaning and the example of each column live in
scripts/lake-docs/columns.toml. The column, type and NULL cells come from
the catalog. --write makes the sections of every page again, between the
markers START and END. It refuses, and writes nothing, when a table, view
or column of the schema has no meaning in the file, or when the file names
one the schema does not have.

A change that adds a table or a column: write the catalog again (see the
head of catalog.txt), add the meaning and an example to columns.toml, run
this script with --write, and read the difference.

usage: check-lake-docs.py [--root DIR] [--write]
"""

import argparse
import re
import sys
import tomllib
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CATALOG = Path("tumult-lake/tests/golden/catalog.txt")
MEANINGS = Path("scripts/lake-docs/columns.toml")
PAGES = Path("docs/reference/lake")
START = (
    "<!-- lake-columns: start. Made by scripts/check-lake-docs.py --write "
    "from scripts/lake-docs/columns.toml. Do not edit by hand. -->"
)
END = "<!-- lake-columns: end -->"

TABLE_LINE = re.compile(r"^table (\S+)$")
COLUMN_LINE = re.compile(
    r"^column (\S+) (\d+) (\S+) (.+?) (NOT NULL|NULL)(?: DEFAULT (.*))?$"
)
VIEW_LINE = re.compile(r"^view (\S+) \| ")
VIEW_COLUMN_LINE = re.compile(r"^view column (\S+) (\d+) (\S+) (.+)$")
OTHER_LINE = re.compile(r"^(#|constraint |index |macro |sequence |schema_meta |$)")
HEADING = re.compile(r"^#{2,3} `([^`]+)`\s*$")
ROW = re.compile(r"^\| `([^`]+)` \| `([^`]+)` \|")


@dataclass
class Column:
    type: str
    nullable: bool
    default: str | None = None


@dataclass
class Relation:
    kind: str
    columns: dict = field(default_factory=dict)


@dataclass
class Section:
    path: str
    line: int
    columns: dict = field(default_factory=dict)


@dataclass
class Finding:
    path: str
    line: int
    rule: str
    detail: str

    def render(self):
        return f"{self.path}:{self.line}: {self.rule}: {self.detail}"


def read_catalog(text):
    """The tables and views of a catalog text, by name, with their columns."""
    schema = {}
    for number, line in enumerate(text.splitlines(), start=1):
        if _read_catalog_line(schema, line):
            continue
        raise ValueError(f"{CATALOG}:{number}: cannot read the line: {line}")
    return schema


def _read_catalog_line(schema, line):
    """Add what `line` says to `schema`. False when it is not a known line."""
    if match := TABLE_LINE.match(line):
        schema[match[1]] = Relation("table")
        return True
    if match := COLUMN_LINE.match(line):
        relation = schema.setdefault(match[1], Relation("table"))
        relation.columns[match[3]] = Column(match[4], match[5] == "NULL", match[6])
        return True
    if match := VIEW_COLUMN_LINE.match(line):
        relation = schema.setdefault(match[1], Relation("view"))
        relation.columns[match[3]] = Column(match[4], True)
        return True
    if match := VIEW_LINE.match(line):
        schema.setdefault(match[1], Relation("view"))
        return True
    return bool(OTHER_LINE.match(line))


def read_reference(root):
    """The sections of the reference pages, by name, as a list per name."""
    sections = {}
    for path in sorted((root / PAGES).glob("*.md")):
        relative = path.relative_to(root).as_posix()
        current = None
        lines = path.read_text(encoding="utf-8").splitlines()
        for number, line in enumerate(lines, start=1):
            if match := HEADING.match(line):
                current = Section(relative, number)
                sections.setdefault(match[1], []).append(current)
                continue
            if line.startswith("#"):
                current = None
                continue
            if current is not None and (match := ROW.match(line)):
                current.columns[match[1]] = (match[2], number)
    return sections


def check(root):
    """Every finding of the reference pages against the catalog."""
    schema = read_catalog((root / CATALOG).read_text(encoding="utf-8"))
    sections = read_reference(root)
    findings = []
    for name in schema:
        if name not in sections:
            findings.append(Finding(CATALOG.as_posix(), 1, "missing-table", name))
    for name, found in sections.items():
        findings.extend(_check_sections(name, found, schema.get(name)))
    findings.extend(_stale_pages(root, schema))
    return findings


def _check_sections(name, found, relation):
    """The findings of the sections that document the relation `name`."""
    first = found[0]
    if relation is None:
        return [Finding(first.path, first.line, "unknown-table", name)]
    findings = [Finding(s.path, s.line, "twice", name) for s in found[1:]]
    for column, wanted in relation.columns.items():
        if column not in first.columns:
            detail = f"{name}.{column}"
            findings.append(Finding(first.path, first.line, "missing-column", detail))
            continue
        shown, line = first.columns[column]
        if shown != wanted.type:
            detail = (
                f"{name}.{column}: {shown} on the page, {wanted.type} in the schema"
            )
            findings.append(Finding(first.path, line, "type-differs", detail))
    for column, (_, line) in first.columns.items():
        if column not in relation.columns:
            detail = f"{name}.{column}"
            findings.append(Finding(first.path, line, "unknown-column", detail))
    return findings


def _stale_pages(root, schema):
    """A finding for each page that --write would change."""
    try:
        meanings = read_meanings(root)
    except (OSError, tomllib.TOMLDecodeError) as error:
        return [Finding(MEANINGS.as_posix(), 1, "stale", f"cannot read: {error}")]
    if _meaning_problems(schema, meanings):
        return []
    findings = []
    for path, text in _pages(root).items():
        made = _made(text, path, schema, meanings)
        if made is not None and made != text:
            relative = path.relative_to(root).as_posix()
            findings.append(Finding(relative, 1, "stale", relative))
    return findings


def read_meanings(root):
    """The meanings file: for each relation its page, its row and columns."""
    with (root / MEANINGS).open("rb") as handle:
        return tomllib.load(handle)


def _meaning_problems(schema, meanings):
    """What the meanings file lacks for the schema, or names beyond it."""
    problems = []
    for name, relation in schema.items():
        given = meanings.get(name)
        if given is None:
            problems.append(Finding(MEANINGS.as_posix(), 1, "no-meaning", name))
            continue
        columns = given.get("columns", {})
        for column in relation.columns:
            if column not in columns:
                detail = f"{name}.{column}"
                problems.append(Finding(MEANINGS.as_posix(), 1, "no-meaning", detail))
        for column in columns:
            if column not in relation.columns:
                detail = f"{name}.{column}"
                problems.append(
                    Finding(MEANINGS.as_posix(), 1, "unknown-meaning", detail)
                )
    for name in meanings:
        if name not in schema:
            problems.append(Finding(MEANINGS.as_posix(), 1, "unknown-meaning", name))
    return problems


def _pages(root):
    """The text of each reference page, by path."""
    return {
        path: path.read_text(encoding="utf-8")
        for path in sorted((root / PAGES).glob("*.md"))
    }


def _made(text, path, schema, meanings):
    """The page `text` with its sections made again, or None with no markers."""
    if START not in text or END not in text:
        return None
    head, rest = text.split(START, 1)
    _, tail = rest.split(END, 1)
    block = render_block(schema, meanings, path.stem)
    return f"{head}{START}\n\n{block}{END}{tail}"


def render_block(schema, meanings, page):
    """The sections of the relations on `page`, in the order of the file."""
    parts = []
    for name, given in meanings.items():
        if given.get("page") != page:
            continue
        parts.append(_render_section(name, schema[name], given))
    return "".join(parts)


def _render_section(name, relation, given):
    """One section: heading, what a row is, and the table of the columns."""
    row = given.get("row", "").strip()
    if relation.kind == "view":
        row = f"A view. {row}"
    lines = [
        f"## `{name}`",
        "",
        row,
        "",
        "| Column | Type | Null | Meaning | Example |",
        "|---|---|---|---|---|",
    ]
    for column, info in relation.columns.items():
        lines.append(_render_row(column, info, given["columns"][column]))
    lines.append("")
    return "\n".join(lines) + "\n"


def _render_row(column, info, given):
    """One row of the table of a section."""
    meaning = _cell(given.get("meaning", "").strip())
    if info.default is not None:
        meaning = f"{meaning} Default `{info.default}`."
    example = given.get("example", "")
    example = f"`{_cell(example)}`" if example else ""
    null = "yes" if info.nullable else "no"
    return f"| `{column}` | `{info.type}` | {null} | {meaning} | {example} |"


def _cell(text):
    """`text` safe inside a cell of a markdown table."""
    return text.replace("|", "\\|").replace("\n", " ")


def write_pages(root):
    """Make the sections of every page again. The problems, if any."""
    schema = read_catalog((root / CATALOG).read_text(encoding="utf-8"))
    meanings = read_meanings(root)
    problems = _meaning_problems(schema, meanings)
    pages = _pages(root)
    stems = {path.stem for path in pages}
    for name, given in meanings.items():
        if given.get("page") not in stems:
            detail = f"{name}: no page {given.get('page')!r}"
            problems.append(Finding(MEANINGS.as_posix(), 1, "no-page", detail))
    if problems:
        return problems
    named = {given.get("page") for given in meanings.values()}
    made = {}
    for path, text in pages.items():
        page = _made(text, path, schema, meanings)
        if page is None and path.stem not in named:
            continue
        if page is None:
            relative = path.relative_to(root).as_posix()
            problems.append(Finding(relative, 1, "no-markers", relative))
            continue
        made[path] = page
    if problems:
        return problems
    for path, page in made.items():
        path.write_text(page, encoding="utf-8")
    return []


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("--root", type=Path, default=ROOT)
    parser.add_argument(
        "--write", action="store_true", help="make the pages again from the schema"
    )
    args = parser.parse_args(argv)
    findings = write_pages(args.root) if args.write else check(args.root)
    for finding in findings:
        print(finding.render())
    if findings:
        print(f"{len(findings)} finding(s) in the lake column reference")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
