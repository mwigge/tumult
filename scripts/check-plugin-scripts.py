#!/usr/bin/env python3
"""Lint for the bundled plugin scripts: what a value of a step may reach.

A value of a step reaches a bundled script as a `TUMULT_*` variable. This
script reads every `.sh` file under `plugins/` and fails on code that
could run such a value, or that changes the host beyond the fault:

- eval: `eval` runs its words as code.
- shell-c-variable: `sh -c` or `bash -c` whose code holds a variable or a
  command output. The code must be fixed text in single quotes; values go
  after it as `$0`, `$1` and so on.
- unquoted-value: a `$TUMULT_*` outside double quotes, where the shell
  splits it into words and reads `*` and `?` in it as file names. An
  assignment (`NAME=$TUMULT_X`) splits nothing and passes.
- recursive-remove: `rm -r` (any spelling) and `find ... -delete`.
- package-manager: a package manager (apt, apt-get, yum, dnf, apk, brew,
  pip, npm and others): a script installs nothing.
- download-and-run: `curl` or `wget` piped into a shell, or a download
  next to a `chmod +x` or a shell that runs a file.
- split-without-set-f: a `for` list or a `set --` that splits a variable
  on blanks, in a script that does not turn off file patterns with
  `set -f`. A word with `*` in it would then name files.

The scan reads the shell text with its quotes: text in quotes and
comments is not code. It does not follow a value into another program,
and it does not read here-documents.

usage: check-plugin-scripts.py [--root DIR] [FILE ...]
"""

import argparse
import re
import sys
from dataclasses import dataclass
from pathlib import Path

PACKAGE_MANAGERS = (
    "apt",
    "apt-get",
    "aptitude",
    "yum",
    "dnf",
    "zypper",
    "pacman",
    "apk",
    "brew",
    "port",
    "snap",
    "pip",
    "pip3",
    "pipx",
    "npm",
    "npx",
    "yarn",
    "gem",
)

# A command word starts the text or follows one of these.
BEFORE_WORD = r"(?:^|(?<=[\s;&|(`]))"
AFTER_WORD = r"(?=$|[\s;&|)`])"

EVAL = re.compile(BEFORE_WORD + r"eval" + AFTER_WORD, re.M)
SHELL_C = re.compile(BEFORE_WORD + r"(?:ba|da|z|k)?sh\s+-c\s+", re.M)
VALUE = re.compile(r"\$\{?TUMULT_")
REMOVE = re.compile(BEFORE_WORD + r"rm\s+(?:-\S*\s+)*-[a-zA-Z]*[rR]", re.M)
LONG_REMOVE = re.compile(BEFORE_WORD + r"rm\s+(?:\S+\s+)*--recursive", re.M)
DELETE = re.compile(BEFORE_WORD + r"find\s[^\n;|&]*\s-delete" + AFTER_WORD, re.M)
MANAGER = re.compile(
    BEFORE_WORD
    + r"(?:sudo\s+)?(?:"
    + "|".join(map(re.escape, PACKAGE_MANAGERS))
    + r")"
    + AFTER_WORD,
    re.M,
)
INTO_SHELL = re.compile(
    BEFORE_WORD
    + r"(?:curl|wget)\s[^\n;&]*\|\s*(?:sudo\s+)?(?:ba|da|z|k)?sh"
    + AFTER_WORD,
    re.M,
)
DOWNLOAD = re.compile(BEFORE_WORD + r"(?:curl|wget)" + AFTER_WORD, re.M)
RUNS_A_FILE = re.compile(
    BEFORE_WORD
    + r"(?:chmod\s+(?:\S+\s+)*\+?[0-7]*x|(?:ba|da)?sh\s+[^-\s]|source\s|\.\s+\S)",
    re.M,
)
ASSIGNMENT = re.compile(r"[A-Za-z_][A-Za-z0-9_]*=")
SPLIT = re.compile(
    BEFORE_WORD + r"(?:for\s+[A-Za-z_][A-Za-z0-9_]*\s+in|set\s+--)\s", re.M
)
NO_PATTERNS = re.compile(BEFORE_WORD + r"set\s+-f" + AFTER_WORD, re.M)


@dataclass
class Finding:
    path: Path
    line: int
    rule: str
    detail: str

    def render(self):
        return f"{self.path}:{self.line}: {self.rule}: {self.detail}"


def quoting(source):
    """The state of each character of `source`: `n` for code, `s` and `d`
    for text in single and double quotes, `c` for a comment. A quote
    character itself is code."""
    states = []
    state = "n"
    index = 0
    while index < len(source):
        char = source[index]
        if state == "c":
            if char == "\n":
                state = "n"
                states.append("n")
            else:
                states.append("c")
        elif state == "s":
            if char == "'":
                state = "n"
                states.append("n")
            else:
                states.append("s")
        elif state == "d":
            if char == "\\" and index + 1 < len(source):
                states.extend("dd")
                index += 2
                continue
            if char == '"':
                state = "n"
                states.append("n")
            else:
                states.append("d")
        else:
            if char == "\\" and index + 1 < len(source):
                states.extend("nn")
                index += 2
                continue
            if char == "#" and (index == 0 or source[index - 1] in " \t\n;"):
                state = "c"
                states.append("c")
            elif char == "'":
                state = "s"
                states.append("n")
            elif char == '"':
                state = "d"
                states.append("n")
            else:
                states.append("n")
        index += 1
    return states


def code_of(source, states):
    """`source` with each character in quotes or in a comment as `_`, so a
    rule reads only the code."""
    return "".join(
        char if state == "n" or char == "\n" else "_"
        for char, state in zip(source, states)
    )


def word_at(source, states, start):
    """The end of the shell word that starts at `start`."""
    end = start
    while end < len(source):
        if states[end] == "n" and source[end] in " \t\n;&|)":
            break
        end += 1
    return end


def word_start(source, states, at):
    """The start of the shell word that holds `at`."""
    start = at
    while start > 0 and not (
        states[start - 1] == "n" and source[start - 1] in " \t\n;&|(`"
    ):
        start -= 1
    return start


def line_of(source, index):
    return source.count("\n", 0, index) + 1


def check_source(source):
    """The findings in the script `source`, in order."""
    states = quoting(source)
    code = code_of(source, states)
    found = []

    def add(index, rule, detail):
        found.append((index, rule, detail))

    for match in EVAL.finditer(code):
        add(match.start(), "eval", "eval runs its words as code")
    for match in SHELL_C.finditer(code):
        end = word_at(source, states, match.end())
        word = range(match.end(), end)
        if any(source[i] == "$" and states[i] in "nd" for i in word):
            add(
                match.start(),
                "shell-c-variable",
                "the code of sh -c must be fixed text",
            )
    for match in VALUE.finditer(code):
        start = word_start(source, states, match.start())
        if ASSIGNMENT.match(source, start):
            continue
        add(
            match.start(), "unquoted-value", "a TUMULT_* value must be in double quotes"
        )
    for pattern in (REMOVE, LONG_REMOVE):
        for match in pattern.finditer(code):
            add(match.start(), "recursive-remove", "rm -r removes a whole tree")
    for match in DELETE.finditer(code):
        add(match.start(), "recursive-remove", "find -delete removes what it finds")
    for match in MANAGER.finditer(code):
        add(match.start(), "package-manager", "a script installs nothing")
    for match in INTO_SHELL.finditer(code):
        add(match.start(), "download-and-run", "a download runs in a shell")
    if not NO_PATTERNS.search(code):
        for match in SPLIT.finditer(code):
            end = code.find("\n", match.end())
            end = len(code) if end < 0 else end
            if "$" in code[match.end() : end]:
                add(
                    match.start(),
                    "split-without-set-f",
                    "a script that splits a value turns off file patterns (set -f)",
                )
    downloads = list(DOWNLOAD.finditer(code))
    if downloads and not INTO_SHELL.search(code):
        for match in RUNS_A_FILE.finditer(code):
            add(
                match.start(),
                "download-and-run",
                "a script that downloads runs no file",
            )
    return [
        (line_of(source, index), rule, detail) for index, rule, detail in sorted(found)
    ]


def scripts_under(root):
    return sorted(path for path in (root / "plugins").rglob("*.sh") if path.is_file())


def check_files(paths, root):
    findings = []
    for path in paths:
        source = path.read_text(encoding="utf-8")
        shown = path.relative_to(root) if path.is_relative_to(root) else path
        for line, rule, detail in check_source(source):
            findings.append(Finding(shown, line, rule, detail))
    return findings


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--root", type=Path, default=Path(__file__).resolve().parent.parent
    )
    parser.add_argument("files", nargs="*", type=Path)
    args = parser.parse_args(argv)
    root = args.root.resolve()
    paths = [path.resolve() for path in args.files] or scripts_under(root)
    if not paths:
        print("check-plugin-scripts: no script found", file=sys.stderr)
        return 1
    findings = check_files(paths, root)
    for finding in findings:
        print(finding.render())
    if findings:
        print(f"check-plugin-scripts: {len(findings)} finding(s)", file=sys.stderr)
        return 1
    print(f"check-plugin-scripts: {len(paths)} scripts, no finding")
    return 0


if __name__ == "__main__":
    sys.exit(main())
