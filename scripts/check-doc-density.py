#!/usr/bin/env python3
"""Check that a docs page is not a wall of text.

Reports, with the file and the reason:
  no-diagram  the page has no diagram: an svg image, an image of a
              `diagrams/` folder, or a mermaid block
  no-table    the page has no table: a markdown table with its separator
              line, or an html `<table>`
  dense       a run of more than --max-words words of prose (300 by
              default) with no break in it

A break is an image, a diagram, a table, a code block or a screenshot
marker (`<!-- Screenshot to come: ... -->`). Headings do not break a run.
Words in front matter, code blocks, tables and html comments are not prose.

This is a line scan, not a markdown parser. An image counts when it starts
its own markdown or html element on the line; an image inside a list item
counts too. Indented code blocks are read as prose.

Usage: scripts/check-doc-density.py [--max-words N] PAGE [PAGE ...]
"""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

MAX_WORDS = 300
FENCE = re.compile(r"^\s*(```|~~~)\s*([\w-]*)")
MD_IMAGE = re.compile(r"!\[[^\]]*\]\(\s*<?([^)\s>]+)")
HTML_IMAGE = re.compile(r"""<img\b[^>]*\bsrc\s*=\s*(["'])(.*?)\1""", re.I)
TABLE_ROW = re.compile(r"^\s*\|")
TABLE_SEPARATOR = re.compile(r"^\s*\|?\s*:?-{3,}:?\s*(\|\s*:?-{3,}:?\s*)*\|?\s*$")
HTML_TABLE = re.compile(r"<table\b", re.I)
SHOT_MARKER = "Screenshot to come:"
WORD = re.compile(r"\w+(?:['’-]\w+)*")


def is_diagram(target: str) -> bool:
    """Whether an image target is a diagram rather than a screenshot."""
    path = target.split("#", 1)[0].split("?", 1)[0].lower()
    return path.endswith(".svg") or "/diagrams/" in path


def images(line: str) -> list[str]:
    """The image targets on a line, markdown and html."""
    return MD_IMAGE.findall(line) + [src for _, src in HTML_IMAGE.findall(line)]


def body_lines(text: str) -> list[tuple[int, str]]:
    """The numbered lines of a page after its front matter."""
    lines = text.splitlines()
    start = 0
    if lines and lines[0].strip() == "---":
        for index in range(1, len(lines)):
            if lines[index].strip() == "---":
                start = index + 1
                break
    return [(number + 1, lines[number]) for number in range(start, len(lines))]


class Scan:
    """The state of one pass over a page."""

    def __init__(self, path: Path, max_words: int):
        self.path = path
        self.max_words = max_words
        self.diagram = False
        self.table = False
        self.dense: list[tuple[str, str, str]] = []
        self.run_start = 0
        self.run_words = 0

    def brk(self) -> None:
        """End the run of prose, and report it when it is too long."""
        if self.run_words > self.max_words:
            detail = f"line {self.run_start}: {self.run_words} words of prose"
            detail += " with no picture, table or code between them"
            self.dense.append((str(self.path), "dense", detail))
        self.run_words = 0

    def prose(self, number: int, line: str) -> None:
        count = len(WORD.findall(line))
        if not count:
            return
        if not self.run_words:
            self.run_start = number
        self.run_words += count


def scan(path: Path, text: str, max_words: int) -> Scan:
    """Walk the lines of a page once and collect what the rules need."""
    state = Scan(path, max_words)
    lines = body_lines(text)
    index = 0
    while index < len(lines):
        number, line = lines[index]
        index += 1
        fence = FENCE.match(line)
        if fence:
            state.brk()
            state.diagram |= fence[2].lower() == "mermaid"
            while index < len(lines) and not lines[index][1].lstrip().startswith(
                fence[1]
            ):
                index += 1
            index += 1
            continue
        if line.lstrip().startswith("<!--"):
            comment = line
            while "-->" not in line and index < len(lines):
                line = lines[index][1]
                comment += " " + line
                index += 1
            if SHOT_MARKER in comment:
                state.brk()
            continue
        next_line = lines[index][1] if index < len(lines) else ""
        if TABLE_ROW.match(line) and TABLE_SEPARATOR.match(next_line):
            state.brk()
            state.table = True
            while index < len(lines) and TABLE_ROW.match(lines[index][1]):
                index += 1
            continue
        if HTML_TABLE.search(line):
            state.brk()
            state.table = True
            continue
        found = images(line)
        if found:
            state.brk()
            state.diagram |= any(is_diagram(target) for target in found)
            continue
        state.prose(number, line)
    state.brk()
    return state


def check(path: Path, max_words: int = MAX_WORDS) -> list[tuple[str, str, str]]:
    """Every failure of one page as (file, rule, detail)."""
    state = scan(path, path.read_text(encoding="utf-8"), max_words)
    failures = []
    if not state.diagram:
        failures.append((str(path), "no-diagram", "add a data model or flow diagram"))
    if not state.table:
        failures.append((str(path), "no-table", "add a table of the main things"))
    return failures + state.dense


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("--max-words", type=int, default=MAX_WORDS)
    parser.add_argument("pages", nargs="+", type=Path)
    args = parser.parse_args()
    missing = [page for page in args.pages if not page.is_file()]
    for page in missing:
        sys.stderr.write(f"{page}: no such page\n")
    if missing:
        return 2
    failures = []
    for page in args.pages:
        failures += check(page, args.max_words)
    for path, rule, detail in failures:
        sys.stdout.write(f"{path}: {rule}: {detail}\n")
    if failures:
        sys.stdout.write(f"{len(failures)} density failures\n")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
