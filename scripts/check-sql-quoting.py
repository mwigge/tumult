#!/usr/bin/env python3
"""Guard for bound values: no Rust code quotes a value into SQL by hand.

A value reaches a statement as a bound parameter (`?` or `$n`), never as
text. This script reads the Rust sources of the workspace and fails on
hand quoting: a `replace` that doubles each single quote of a value so
that it can sit inside a SQL string literal, written as either of

    .replace('\\'', "''")
    .replace("'", "''")

A file that must write a value as SQL text is listed in ALLOWED, with
its reason. An entry that no longer matches any code fails too, so the
list stays true.

Test code is not checked: `tests/` and `benches/` directories, `tests.rs`
files, and items behind `#[cfg(test)]`. Comments are not checked.

usage: check-sql-quoting.py [--root DIR] [FILE ...]
"""

import argparse
import os
import re
import sys
from dataclasses import dataclass
from pathlib import Path

# The files that must write a value as SQL text, each with its reason.
ALLOWED = {
    "scripts/lake-shapes/dump_shape.rs": (
        "writes the rows of a lake shape as the text of a SQL file; it runs no statement"
    ),
    "tumult-lake/src/duckdb_store/value_text.rs": (
        "prints a value of a query result as a person reads it; it builds no statement"
    ),
}

SKIPPED_DIRS = {".git", "target", "node_modules"}

HAND_QUOTING = re.compile(r"""\.replace\(\s*(?:'\\''|"'")\s*,\s*"''"\s*\)""")
CFG_TEST = re.compile(r"#\[cfg\(test\)\]")


@dataclass
class Finding:
    path: Path
    line: int
    rule: str
    detail: str

    def render(self):
        return f"{self.path}:{self.line}: {self.rule}: {self.detail}"


def _string_end(source, start):
    """Index just past the string literal whose opening quote is at `start`."""
    index = start + 1
    while index < len(source):
        if source[index] == "\\":
            index += 2
            continue
        if source[index] == '"':
            return index + 1
        index += 1
    return len(source)


def _raw_string_end(source, start):
    """End of a raw string literal starting at `start` (`r`), or None."""
    index = start + 1
    hashes = 0
    while index < len(source) and source[index] == "#":
        hashes += 1
        index += 1
    if index >= len(source) or source[index] != '"':
        return None
    close = source.find('"' + "#" * hashes, index + 1)
    return len(source) if close < 0 else close + 1 + hashes


def _char_end(source, start):
    """End of a char literal at `start`, or None when it is a lifetime."""
    if source.startswith("\\", start + 1):
        close = source.find("'", start + 3)
        return None if close < 0 else close + 1
    if source.startswith("'", start + 2):
        return start + 3
    return None


def _comment_end(source, start):
    """End of the comment that starts at `start`."""
    if source.startswith("//", start):
        end = source.find("\n", start)
        return len(source) if end < 0 else end
    depth, index = 0, start
    while index < len(source):
        if source.startswith("/*", index):
            depth += 1
            index += 2
        elif source.startswith("*/", index):
            depth -= 1
            index += 2
            if depth == 0:
                return index
        else:
            index += 1
    return len(source)


def _blank(text):
    """`text` with everything but its line breaks blanked."""
    return "".join(c if c == "\n" else " " for c in text)


def _literal_end(source, index):
    """End of the string or char literal at `index`, or None."""
    char = source[index]
    if char == '"':
        return _string_end(source, index)
    if char == "'":
        return _char_end(source, index)
    word_start = index == 0 or not (
        source[index - 1].isalnum() or source[index - 1] == "_"
    )
    if char == "r" and word_start:
        return _raw_string_end(source, index)
    return None


def split_source(source):
    """`(code, shape)`: `source` with comments blanked, and the same with
    the contents of its literals blanked too. Both keep the length and the
    line breaks of `source`, so an offset in one is an offset in all."""
    code, shape, index = [], [], 0
    while index < len(source):
        if source.startswith(("//", "/*"), index):
            end = _comment_end(source, index)
            blank = _blank(source[index:end])
            code.append(blank)
            shape.append(blank)
            index = end
            continue
        end = _literal_end(source, index)
        if end is None:
            code.append(source[index])
            shape.append(source[index])
            index += 1
            continue
        literal = source[index:end]
        code.append(literal)
        shape.append(literal[0] + _blank(literal[1:-1]) + literal[-1])
        index = end
    return "".join(code), "".join(shape)


def _matching_close(shape, open_index):
    """Index of the bracket that closes the one at `open_index`."""
    depth = 0
    for index in range(open_index, len(shape)):
        if shape[index] == "{":
            depth += 1
        elif shape[index] == "}":
            depth -= 1
            if depth == 0:
                return index
    return len(shape) - 1


def test_item_spans(shape):
    """The `(start, end)` of every item behind `#[cfg(test)]`."""
    spans = []
    for match in CFG_TEST.finditer(shape):
        brace = shape.find("{", match.end())
        semicolon = shape.find(";", match.end())
        if brace < 0 and semicolon < 0:
            continue
        if brace < 0 or 0 <= semicolon < brace:
            spans.append((match.start(), semicolon + 1))
            continue
        spans.append((match.start(), _matching_close(shape, brace) + 1))
    return spans


def check_source(source, path=Path("<source>")):
    """Hand quoting in the code of `source`, outside its test items."""
    code, shape = split_source(source)
    tests = test_item_spans(shape)
    findings = []
    for match in HAND_QUOTING.finditer(code):
        if any(start <= match.start() < end for start, end in tests):
            continue
        line = source.count("\n", 0, match.start()) + 1
        findings.append(
            Finding(path, line, "hand-quoting", "bind the value as a parameter")
        )
    return findings


def is_test_path(path):
    """Whether `path` holds test or bench code only."""
    parts = path.parts
    return "tests" in parts[:-1] or "benches" in parts[:-1] or path.name == "tests.rs"


def rust_sources(root):
    """The checked Rust files under `root`, relative to it, sorted."""
    sources = []
    for directory, subdirectories, files in os.walk(root):
        subdirectories[:] = [
            name for name in subdirectories if name not in SKIPPED_DIRS
        ]
        relative = Path(directory).relative_to(root)
        sources.extend(relative / name for name in files if name.endswith(".rs"))
    return sorted(path for path in sources if not is_test_path(path))


def check_tree(root, allowed=None):
    """Findings for every checked Rust file under `root`, and for each
    entry of `allowed` that matches no code."""
    allowed = ALLOWED if allowed is None else allowed
    findings, used = [], set()
    for relative in rust_sources(root):
        source = (root / relative).read_text(encoding="utf-8")
        found = check_source(source, relative)
        if relative.as_posix() in allowed:
            used.update([relative.as_posix()] if found else [])
            continue
        findings.extend(found)
    for path in sorted(set(allowed) - used):
        findings.append(
            Finding(
                Path(path), 0, "stale-allow", "no hand quoting left; remove the entry"
            )
        )
    return findings


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument(
        "--root", type=Path, default=Path(__file__).resolve().parent.parent
    )
    parser.add_argument("files", nargs="*", type=Path)
    options = parser.parse_args(argv)

    if options.files:
        findings = []
        for path in options.files:
            findings.extend(check_source(path.read_text(encoding="utf-8"), path))
    else:
        findings = check_tree(options.root)
    for finding in findings:
        print(finding.render())
    if findings:
        print(f"{len(findings)} value(s) quoted into SQL by hand; bind them instead")
        return 1
    print(f"sql quoting ok ({len(ALLOWED)} allowed files)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
