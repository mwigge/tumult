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
  on blanks where file patterns are on: no `set -f` before it, or a
  `set +f` after the last `set -f`. A word with `*` in it would then name
  files.
- value-as-program: a command whose first word is a variable or a command
  output (`"$X" args`, `exec "$X"`, `"$@"`): a value would name the
  program.
- pipe-into-shell: a pipe into a shell (`| sh`, `| /bin/sh`, `| env sh`),
  or a login shell (`bash -lc`), which reads the files of the user.
- source-variable: `.` or `source` of a file that a variable names, other
  than a file of the plugin found from the folder of the script.
- trap-variable: `trap` whose code holds a variable or a command output.
- value-in-program-text: a variable in the program text of `awk`, `sed`,
  `perl`, `python`, `ruby` or `node`, or `sed` with its `e` command. A
  value goes after fixed program text, or to `awk -v`.
- awk-runs-a-value: awk program text that starts a command a variable or
  `ARGV` names: `system(x)`, `x | getline` or `print | x`. A command awk
  starts is a fixed string.
- heredoc-into-shell: a here-document with an expansion in it, read by a
  shell (`sh <<EOF`). A shell reads only a quoted here-document
  (`sh <<'EOF'`).
- bundled-only-form: with `--operator`, a manifest of an operator plugin
  that uses `entry_names` or a target with `absent: all`, with or without
  quotes. Those forms are for the bundled functions only; the plugin
  loader refuses them too. `--operator FOLDER ...` checks the plugin in
  each folder, its manifest and its scripts.
- program-by-path: a program named by its full path (`/usr/bin/x`). A
  program is found through the private folder of programs only.

A value as the program of `env`, `timeout`, `nice`, `nohup`, `setsid`,
`xargs` or `find -exec` is a value-as-program too. The fixed code of
`sh -c` is read as a script of its own, so `sh -c '"$1" a'` and
`sh -c 'eval "$1"'` are found there.

An unquoted copy of a value (`X="$TUMULT_Y"`, then `$X` outside quotes) is
an unquoted-value too. A package manager named by its path is a
package-manager, `rmdir -p` a recursive-remove, and a download that is
saved and then started by its path a download-and-run.

Each `plugin.toon` is read with its scripts as well:

- unread-argument: a declared argument whose `TUMULT_*` variable its
  script never expands, nor a file of the plugin it sources or runs. The
  value of such an argument changes nothing the script does. A read is
  `$TUMULT_X` or `${TUMULT_X...}` in code or in double quotes, on a line
  that does not start with `echo`, `printf` or a `log*` function. Limits:
  a copy of the value (`X="$TUMULT_X"`) counts as a read even when the
  copy only reaches a message; the sentinel test of the plugin scripts in
  tumult-cli finds that case. A here-document is not read.
- exec-at-defaults: a function whose script runs another script of the
  plugin (`exec`, `sh`, `bash` or `.` of a file found from the folder of
  the script), and that does not declare an argument of the function of
  that script. The other script then takes its default, such as
  localhost.

The scan reads the shell text with its quotes: text in quotes and
comments is not code. It does not follow a value into another program,
and it does not read here-documents.

usage: check-plugin-scripts.py [--root DIR] [FILE ...]
       check-plugin-scripts.py --operator FOLDER ...
"""

import argparse
import re
import shlex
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
SHELL_C = re.compile(BEFORE_WORD + r"(?:ba|da|z|k)?sh\s+-[a-zA-Z]*c\s+", re.M)
LOGIN_SHELL = re.compile(BEFORE_WORD + r"(?:ba|da|z|k)?sh\s+-[a-zA-Z]*l", re.M)
PIPE_SHELL = re.compile(
    r"(?<!\|)\|(?!\|)\s*(?:sudo\s+)?(?:env\s+)?(?:/usr/bin/|/bin/)?(?:ba|da|z|k)?sh"
    + AFTER_WORD
)
COMMAND_START = re.compile(
    r"(?:^|[;&|(])[ \t]*(?:(?:then|do|else|elif|if|while|until|!)[ \t]+)*"
    r"(?:(?:exec|command)[ \t]+)?",
    re.M,
)
SOURCE = re.compile(BEFORE_WORD + r"(?:\.|source)[ \t]+", re.M)
TRAP = re.compile(BEFORE_WORD + r"trap[ \t]+", re.M)
PROGRAM_TEXT = re.compile(
    BEFORE_WORD
    + r"(awk|gawk|mawk|nawk|sed|perl|python|python3|ruby|node)"
    + AFTER_WORD,
    re.M,
)
# A file of the plugin, found from the folder of the script.
OWN_FOLDER = ('$(dirname "$0")', '$(dirname -- "$0")')
SCRIPT_FOLDER = re.compile(
    r'^\s*SCRIPT_DIR="\$\(cd "\$\(dirname "\$0"\)" && pwd\)"\s*$', re.M
)
SED_E_FLAG = re.compile(r"s(.)(?:(?!\1).)*\1(?:(?!\1).)*\1[a-zA-Z0-9]*e")
SED_E_COMMAND = re.compile(r"(?:^|[;{\n])\s*e(?:\s|$)")
COPY = re.compile(
    r"^[ \t]*(?:export[ \t]+|local[ \t]+|readonly[ \t]+)?([A-Za-z_][A-Za-z0-9_]*)=\"?\$\{?TUMULT_",
    re.M,
)
VALUE = re.compile(r"\$\{?TUMULT_")
REMOVE = re.compile(BEFORE_WORD + r"rm\s+(?:-\S*\s+)*-[a-zA-Z]*[rR]", re.M)
LONG_REMOVE = re.compile(BEFORE_WORD + r"rm\s+(?:\S+\s+)*--recursive", re.M)
RMDIR_PARENTS = re.compile(
    BEFORE_WORD + r"rmdir[^\S\n]+(?:\S+[^\S\n]+)*-[a-zA-Z]*p", re.M
)
DELETE = re.compile(BEFORE_WORD + r"find\s[^\n;|&]*\s-delete" + AFTER_WORD, re.M)
MANAGER = re.compile(
    BEFORE_WORD
    + r"(?:sudo\s+)?(?:/[\w./-]*/)?(?:"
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
# Programs that run the rest of their words as a command, with the options
# of each that take a word of their own.
RUNNERS = {
    "env": ("-u", "--unset", "-C", "--chdir", "-S", "--split-string"),
    "timeout": ("-s", "--signal", "-k", "--kill-after"),
    "nice": ("-n", "--adjustment"),
    "nohup": (),
    "setsid": (),
    "xargs": ("-I", "-n", "-P", "-d", "-L", "-s", "-E", "-a", "--delimiter"),
}
FIND_EXEC = re.compile(BEFORE_WORD + r"-(?:exec|execdir|ok|okdir)" + AFTER_WORD, re.M)
AWK_SYSTEM = re.compile(r"\bsystem\s*\(\s*(?!\")")
AWK_GETLINE = re.compile(r"([^\s|])\s*(?<!\|)\|(?!\|)\s*getline\b")
AWK_PRINT_PIPE = re.compile(r"\bprintf?\b[^;}\n]*?(?<!\|)\|(?!\|)\s*(?!\")[A-Za-z_]")
SHELL_BEFORE_HEREDOC = re.compile(
    r"(?:^|[;&|(])\s*(?:exec\s+)?(?:/\S*/)?(?:ba|da|z|k)?sh(?:\s+-\S+)*\s*$"
)
SPLIT = re.compile(
    BEFORE_WORD + r"(?:for\s+[A-Za-z_][A-Za-z0-9_]*\s+in|set\s+--)\s", re.M
)
PATTERNS_SWITCH = re.compile(
    BEFORE_WORD + r"set\s+(?:([-+])[a-zA-Z]*f[a-zA-Z]*|([-+])o\s+noglob)" + AFTER_WORD,
    re.M,
)


@dataclass
class Finding:
    path: Path
    line: int
    rule: str
    detail: str

    def render(self):
        return f"{self.path}:{self.line}: {self.rule}: {self.detail}"


HEREDOC = re.compile(r"<<-?[ \t]*(['\"]?)([A-Za-z_][A-Za-z0-9_]*)\1")


def heredoc_bodies(source):
    """The start and the end of each here-document body of `source`."""
    bodies = []
    lines = source.splitlines(keepends=True)
    offset = 0
    index = 0
    while index < len(lines):
        line = lines[index]
        offset_next = offset + len(line)
        match = HEREDOC.search(line)
        index += 1
        if match and not line.lstrip().startswith("#"):
            tag = match.group(2)
            start = offset_next
            end = start
            while index < len(lines):
                body_line = lines[index]
                index += 1
                if body_line.strip() == tag:
                    offset_next = end + len(body_line)
                    break
                end += len(body_line)
                offset_next = end
            bodies.append((start, end))
        offset = offset_next
    return bodies


def quoting(source):
    """The state of each character of `source`: `n` for code, `x` for code
    in a command substitution, `s` and `d` for text in single and double
    quotes, `c` for a comment and `h` for a here-document body. A quote
    character itself has the state of the code around it."""
    bodies = heredoc_bodies(source)
    plain = list(source)
    for start, end in bodies:
        for i in range(start, end):
            if plain[i] != "\n":
                plain[i] = " "
    text = "".join(plain)
    states = []
    # Each frame: its mode and, for code, the depth of its parentheses.
    stack = [["n", 0]]
    index = 0
    while index < len(text):
        char = text[index]
        frame = stack[-1]
        mode = frame[0]
        if mode == "c":
            if char == "\n":
                stack.pop()
                states.append(stack[-1][0])
            else:
                states.append("c")
        elif mode == "s":
            if char == "'":
                stack.pop()
                states.append(stack[-1][0])
            else:
                states.append("s")
        elif mode == "d":
            if char == "\\" and index + 1 < len(text):
                states.extend("dd")
                index += 2
                continue
            if char == '"':
                stack.pop()
                states.append(stack[-1][0])
            elif text.startswith("$(", index):
                states.extend("xx")
                stack.append(["x", 0])
                index += 2
                continue
            else:
                states.append("d")
        else:
            if char == "\\" and index + 1 < len(text):
                states.extend(mode * 2)
                index += 2
                continue
            if char == "#" and (index == 0 or text[index - 1] in " \t\n;"):
                stack.append(["c", 0])
                states.append("c")
            elif char == "'":
                states.append(mode)
                stack.append(["s", 0])
            elif char == '"':
                states.append(mode)
                stack.append(["d", 0])
            elif text.startswith("$(", index):
                states.extend(mode * 2)
                stack.append(["x", 0])
                index += 2
                continue
            elif char == "(":
                frame[1] += 1
                states.append(mode)
            elif char == ")":
                if mode == "x" and frame[1] == 0:
                    states.append("x")
                    stack.pop()
                else:
                    frame[1] = max(0, frame[1] - 1)
                    states.append(mode)
            else:
                states.append(mode)
        index += 1
    for start, end in bodies:
        for i in range(start, end):
            if source[i] != "\n":
                states[i] = "h"
    return states


def code_of(source, states):
    """`source` with each character in quotes or in a comment as `_`, so a
    rule reads only the code."""
    return "".join(
        char if state in "nx" or char == "\n" else "_"
        for char, state in zip(source, states)
    )


def word_at(source, states, start):
    """The end of the shell word that starts at `start`."""
    mode = states[start] if states[start] in "nx" else "n"
    end = start
    while end < len(source):
        if states[end] == mode and source[end] in " \t\n;&|)":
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


def expands(source, states, start, end):
    """Whether the text from `start` to `end` holds a `$` that the shell
    expands: outside single quotes and not after a backslash."""
    return any(
        source[i] == "$" and states[i] in "nxd" and (i == 0 or source[i - 1] != "\\")
        for i in range(start, end)
    )


def next_word(source, states, at):
    """The start and the end of the next shell word at or after `at` on the
    same line, or `None`."""
    while at < len(source) and source[at] in " \t":
        at += 1
    if at >= len(source) or source[at] in "\n;&|)":
        return None
    return at, word_at(source, states, at)


def continues_a_line(source, at):
    """Whether `at` starts a line that goes on from a line that ends with a
    backslash."""
    if at > 0 and source[at - 1] != "\n" and at != 0:
        line_start = source.rfind("\n", 0, at) + 1
        if source[line_start:at].strip():
            return False
        at = line_start
    return at >= 2 and source[at - 1] == "\n" and source[at - 2] == "\\"


def fixed_variables(source):
    """The variables that every assignment of `source` gives a fixed word,
    such as `RUNTIME=docker`: as a program they name no value."""
    fixed = {}
    for match in re.finditer(
        r"(?:^|[;&|(\s])([A-Za-z_][A-Za-z0-9_]*)=(\S*)", source, re.M
    ):
        name, value = match.group(1), match.group(2)
        plain = re.fullmatch(r"['\"]?[A-Za-z0-9_.-]+['\"]?", value) is not None
        fixed[name] = fixed.get(name, True) and plain
    # A value that validate_enum checks is one of its fixed words.
    for match in re.finditer(
        r'validate_enum\s+"[^"]*"\s+"\$\{?([A-Za-z_][A-Za-z0-9_]*)\}?"', source
    ):
        fixed[match.group(1)] = True
    return {name for name, plain in fixed.items() if plain}


def patterns_off_at(code, index):
    """Whether file patterns are off at `index`: the last `set -f` or
    `set +f` before it is `set -f`."""
    off = False
    for match in PATTERNS_SWITCH.finditer(code, 0, index):
        off = (match.group(1) or match.group(2)) == "-"
    return off


def program_text(source, states, name, at):
    """The start and the end of the program text of the command `name`
    whose words start at `at`, or `None`."""
    word = next_word(source, states, at)
    while word:
        start, end = word
        text = source[start:end]
        if name in ("perl", "ruby", "node") and text == "-e":
            return next_word(source, states, end)
        if name.startswith("python") and text == "-c":
            return next_word(source, states, end)
        if name == "sed" and text in ("-e", "--expression"):
            return next_word(source, states, end)
        if (
            text.startswith("-")
            and name not in ("perl", "ruby", "node")
            and not name.startswith("python")
        ):
            if name.endswith("awk") and text in ("-F", "-v", "-f"):
                skipped = next_word(source, states, end)
                if skipped is None:
                    return None
                if text == "-f":
                    return None
                end = skipped[1]
            elif name == "sed" and text == "-f":
                return None
            word = next_word(source, states, end)
            continue
        if text.startswith("-"):
            word = next_word(source, states, end)
            continue
        if name in ("perl", "ruby", "node") or name.startswith("python"):
            return None
        return start, end
    return None


def is_a_value(source, states, word, fixed):
    """Whether the word from `word[0]` to `word[1]` is a value: it starts
    with an expansion that is not a variable of a fixed word."""
    start, end = word
    if states[start] not in "nx" or not (
        source.startswith("$", start) or source.startswith('"$', start)
    ):
        return False
    name = re.fullmatch(
        r"\$\{?([A-Za-z_][A-Za-z0-9_]*)\}?", source[start:end].strip('"')
    )
    return not (name and name.group(1) in fixed)


def program_of_runner(source, states, at):
    """The word a runner that starts at `at` runs as its program, after its
    options, the assignments of `env` and the time of `timeout`, or
    `None`."""
    word = next_word(source, states, at)
    while word:
        name = source[word[0] : word[1]]
        if name not in RUNNERS:
            return word
        takes_a_word = RUNNERS[name]
        word = next_word(source, states, word[1])
        timed = name == "timeout"
        while word:
            text = source[word[0] : word[1]]
            if text in takes_a_word:
                word = next_word(source, states, word[1])
            elif text.startswith("-") or (name == "env" and ASSIGNMENT.match(text)):
                pass
            elif timed:
                timed = False
            else:
                break
            word = word and next_word(source, states, word[1])
    return None


def split_holding(code, index):
    """Whether the word at `index` is in the list of a `for` or a `set --`
    of the same command."""
    line_start = code.rfind("\n", 0, index) + 1
    for split in SPLIT.finditer(code, line_start, index):
        if not re.search(r"[;&|(\n]", code[split.end() : index]):
            return True
    return False


def literal_of(text):
    """The text the shell word `text` stands for, without its quotes, or
    `None` when it can not be read."""
    try:
        words = shlex.split(text, posix=True)
    except ValueError:
        return None
    return words[0] if len(words) == 1 else None


def heredocs_into_a_shell(source, states):
    """The start of each here-document with an expansion in it that a
    shell reads."""
    bodies = {start: end for start, end in heredoc_bodies(source)}
    found = []
    offset = 0
    for line in source.splitlines(keepends=True):
        match = HEREDOC.search(line)
        at = offset + (match.start() if match else 0)
        offset += len(line)
        if not match or states[at] not in "nx" or match.group(1):
            continue
        if not SHELL_BEFORE_HEREDOC.search(line[: match.start()]):
            continue
        body = source[offset : bodies.get(offset, offset)]
        if "$" in body or "`" in body:
            found.append(at)
    return found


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
        if any(source[i] == "$" and states[i] in "nxd" for i in word):
            add(
                match.start(),
                "shell-c-variable",
                "the code of sh -c must be fixed text",
            )
            continue
        inner = literal_of(source[match.end() : end])
        for _, rule, detail in check_source(inner) if inner else []:
            add(match.start(), rule, f"{detail}, in the code of sh -c")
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
    for match in SPLIT.finditer(code):
        end = code.find("\n", match.end())
        end = len(code) if end < 0 else end
        if "$" in code[match.end() : end] and not patterns_off_at(code, match.start()):
            add(
                match.start(),
                "split-without-set-f",
                "a script that splits a value turns off file patterns (set -f) first",
            )
    for match in RMDIR_PARENTS.finditer(code):
        add(match.start(), "recursive-remove", "rmdir -p removes the folders above")
    fixed = fixed_variables(source)
    for match in COMMAND_START.finditer(code):
        at = match.end()
        if continues_a_line(source, match.start()):
            continue
        if source.startswith("((", match.start() - 1):
            continue
        if match.start() > 0 and states[match.start() - 1] not in "nx":
            continue
        if (
            at < len(source)
            and states[at] in "nx"
            and (source.startswith("$", at) or source.startswith('"$', at))
        ):
            word = source[at : word_at(source, states, at)].strip('"')
            name = re.fullmatch(r"\$\{?([A-Za-z_][A-Za-z0-9_]*)\}?", word)
            if name and name.group(1) in fixed:
                continue
            add(at, "value-as-program", "a value or a command output names the program")
            continue
        if at >= len(source) or states[at] not in "nx":
            continue
        program = (at, word_at(source, states, at))
        if source[at : program[1]] in RUNNERS:
            program = program_of_runner(source, states, at)
            if program is None:
                continue
            if is_a_value(source, states, program, fixed):
                add(
                    program[0],
                    "value-as-program",
                    "a value names the program of a runner",
                )
                continue
        if source.startswith("/", program[0]) and states[program[0]] in "nx":
            add(
                program[0],
                "program-by-path",
                "a program is found through the private PATH",
            )
    for match in FIND_EXEC.finditer(code):
        word = next_word(source, states, match.end())
        if word and is_a_value(source, states, word, fixed):
            add(
                match.start(),
                "value-as-program",
                "a value names the program of find -exec",
            )
    for at in heredocs_into_a_shell(source, states):
        add(at, "heredoc-into-shell", "a shell reads only a quoted here-document")
    for match in PIPE_SHELL.finditer(code):
        line_start = code.rfind("\n", 0, match.start()) + 1
        line_end = code.find("\n", match.start())
        line = code[line_start : len(code) if line_end < 0 else line_end]
        if not INTO_SHELL.search(line):
            add(match.start(), "pipe-into-shell", "a pipe runs in a shell")
    for match in LOGIN_SHELL.finditer(code):
        add(
            match.start(),
            "pipe-into-shell",
            "a login shell reads the files of the user",
        )
    own_script_folder = bool(SCRIPT_FOLDER.search(source))
    for match in SOURCE.finditer(code):
        word = next_word(source, states, match.end())
        if word is None:
            continue
        text = source[word[0] : word[1]]
        for allowed in OWN_FOLDER:
            text = text.replace(allowed, "")
        if own_script_folder:
            text = text.replace("${SCRIPT_DIR}", "").replace("$SCRIPT_DIR", "")
        if "$" in text:
            add(
                match.start(),
                "source-variable",
                "a loaded file is a file of the plugin",
            )
    for match in TRAP.finditer(code):
        word = next_word(source, states, match.end())
        if word and expands(source, states, *word):
            add(match.start(), "trap-variable", "the code of trap must be fixed text")
    for match in PROGRAM_TEXT.finditer(code):
        name = match.group(1)
        text = program_text(source, states, name, match.end())
        if text is None:
            continue
        start, end = text
        body = source[start:end]
        getline = [m for m in AWK_GETLINE.finditer(body) if m.group(1) != '"']
        if name.endswith("awk") and (
            AWK_SYSTEM.search(body) or getline or AWK_PRINT_PIPE.search(body)
        ):
            add(
                match.start(),
                "awk-runs-a-value",
                "a command awk starts is a fixed string",
            )
        if expands(source, states, start, end) or (
            name == "sed"
            and (SED_E_FLAG.search(body) or SED_E_COMMAND.search(body.strip("'\"")))
        ):
            add(
                match.start(),
                "value-in-program-text",
                "program text is fixed; a value goes after it or to awk -v",
            )
    for name in sorted(set(COPY.findall(source))):
        for match in re.finditer(
            r"\$\{?" + re.escape(name) + r"(?![A-Za-z0-9_])", code
        ):
            word = word_start(source, states, match.start())
            if ASSIGNMENT.match(source, word):
                continue
            if split_holding(code, match.start()) and patterns_off_at(
                code, match.start()
            ):
                continue
            add(
                match.start(),
                "unquoted-value",
                "a copy of a TUMULT_* value must be in double quotes",
            )
    downloads = list(DOWNLOAD.finditer(code))
    if downloads and not INTO_SHELL.search(code):
        for match in RUNS_A_FILE.finditer(code):
            add(
                match.start(),
                "download-and-run",
                "a script that downloads runs no file",
            )
        for match in COMMAND_START.finditer(code):
            at = match.end()
            word = source[at : at + 3]
            if continues_a_line(source, match.start()):
                continue
            if (
                at < len(source)
                and states[at] in "nx"
                and (word.startswith(("./", "/", "$", '"$', '"./', '"/')))
            ):
                add(at, "download-and-run", "a script that downloads runs no file")
    return [
        (line_of(source, index), rule, detail) for index, rule, detail in sorted(found)
    ]


MANIFEST_FUNCTION = re.compile(r"^  - name: (\S+)$")
MANIFEST_SCRIPT = re.compile(r"^    script: (\S+)$")
MANIFEST_ARGUMENT = re.compile(r"^      - name: (\S+)$")
# A file of the plugin, found from the folder of the script: `"$(dirname
# "$0")/x"` or `"${SCRIPT_DIR}/x"`.
OWN_FILE = r'"(?:\$\(dirname "\$0"\)|\$\{SCRIPT_DIR\}|\$SCRIPT_DIR)/([^"$]+)"'
SOURCED = re.compile(BEFORE_WORD + r"(?:\.|source)\s+" + OWN_FILE, re.M)
RUNS = re.compile(
    r"(?:\bexec\s+(?:sh\s+|bash\s+)?|(?:^|(?<=[\s;&|(]))(?:sh|bash|\.|source)\s+)"
    + OWN_FILE,
    re.M,
)
EXPANSION = re.compile(r"\$\{?(TUMULT_[A-Z0-9_]+)")
MESSAGE_LINE = re.compile(r"^\s*(?:echo|printf|log\w*)\b")


def functions_of(manifest):
    """Each function of `manifest`: its name, its script and its arguments."""
    functions = []
    for line in manifest.splitlines():
        if match := MANIFEST_FUNCTION.match(line):
            functions.append({"name": match.group(1), "script": None, "arguments": []})
        elif functions and (match := MANIFEST_SCRIPT.match(line)):
            functions[-1]["script"] = match.group(1).strip('"')
        elif functions and (match := MANIFEST_ARGUMENT.match(line)):
            functions[-1]["arguments"].append(match.group(1))
    return functions


def expanded(source):
    """The `TUMULT_*` variables `source` expands in code or in double
    quotes, outside a line of a message."""
    states = quoting(source)
    found = set()
    for match in EXPANSION.finditer(source):
        if states[match.start()] not in "nxd":
            continue
        start = source.rfind("\n", 0, match.start()) + 1
        if MESSAGE_LINE.match(source[start : match.start()] + " "):
            continue
        found.add(match.group(1))
    return found


def variables_read_by(path, seen):
    """The variables `path` and each file of the plugin it sources or runs
    expand."""
    if path in seen or not path.is_file():
        return set()
    seen.add(path)
    source = path.read_text(encoding="utf-8")
    found = expanded(source)
    for match in list(SOURCED.finditer(source)) + list(RUNS.finditer(source)):
        found |= variables_read_by((path.parent / match.group(1)).resolve(), seen)
    return found


BUNDLED_ONLY_FORM = re.compile(
    r"""^\s+"?(entry_names)"?\s*:|^\s+"?(absent"?\s*:\s*(["']?)all\3)\s*$"""
)
BUNDLED_ONLY_FIX = (
    "it is for the bundled functions only. Mark the function "
    "on_a_service: listed and take the value as a checked argument"
)


def bundled_only_forms(shown, text):
    """The findings of an operator manifest that uses a form only a bundled
    function may use: `entry_names`, or a target with `absent: all`."""
    findings = []
    function = None
    for number, line in enumerate(text.splitlines(), start=1):
        if match := MANIFEST_FUNCTION.match(line):
            function = match.group(1)
        if match := BUNDLED_ONLY_FORM.match(line):
            form = match.group(1) or match.group(2)
            detail = f"{function} uses {form}: {BUNDLED_ONLY_FIX}"
            findings.append(Finding(shown, number, "bundled-only-form", detail))
    return findings


def shown_path(path, root):
    """`path` from `root` when it is under it, else as it is."""
    return path.relative_to(root) if path.is_relative_to(root) else path


def check_manifests(root, operator=False, plugins=None):
    """The findings of each `plugin.toon` with its scripts: of `plugins`,
    each a plugin folder, else of each folder in `root/plugins`. With
    `operator`, the plugins are an operator's, not bundled ones."""
    findings = []
    if plugins is None:
        plugins = [m.parent for m in sorted((root / "plugins").glob("*/plugin.toon"))]
    for plugin in plugins:
        manifest = plugin / "plugin.toon"
        text = manifest.read_text(encoding="utf-8")
        shown = shown_path(manifest, root)
        if operator:
            findings += bundled_only_forms(shown, text)
        functions = functions_of(text)
        by_script = {
            (plugin / f["script"]).resolve(): f for f in functions if f["script"]
        }
        for function in functions:
            if not function["script"]:
                continue
            script = (plugin / function["script"]).resolve()
            read = variables_read_by(script, set())
            for argument in function["arguments"]:
                variable = "TUMULT_" + argument.upper()
                if variable not in read:
                    findings.append(
                        Finding(
                            shown,
                            1,
                            "unread-argument",
                            (
                                f"{function['name']} declares {argument}; "
                                f"its scripts never read {variable}"
                            ),
                        )
                    )
            if not script.is_file():
                continue
            for match in RUNS.finditer(script.read_text(encoding="utf-8")):
                other = by_script.get((script.parent / match.group(1)).resolve())
                if other is None:
                    continue
                for argument in other["arguments"]:
                    if argument not in function["arguments"]:
                        findings.append(
                            Finding(
                                shown,
                                1,
                                "exec-at-defaults",
                                (
                                    f"{function['name']} runs {other['script']} "
                                    f"and does not declare {argument}"
                                ),
                            )
                        )
    return findings


def scripts_under(root):
    return sorted(path for path in (root / "plugins").rglob("*.sh") if path.is_file())


def check_files(paths, root):
    findings = []
    for path in paths:
        source = path.read_text(encoding="utf-8")
        shown = shown_path(path, root)
        for line, rule, detail in check_source(source):
            findings.append(Finding(shown, line, rule, detail))
    return findings


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--root", type=Path, default=Path(__file__).resolve().parent.parent
    )
    parser.add_argument(
        "--operator",
        action="store_true",
        help="the plugins are an operator's: refuse the forms for bundled functions "
        "only. Each argument is then a plugin folder",
    )
    parser.add_argument("files", nargs="*", type=Path)
    args = parser.parse_args(argv)
    root = args.root.resolve()
    if args.operator and args.files:
        return report(*check_operator_folders([f.resolve() for f in args.files], root))
    paths = [path.resolve() for path in args.files] or scripts_under(root)
    if not paths:
        print("check-plugin-scripts: no script found", file=sys.stderr)
        return 1
    findings = check_files(paths, root)
    if not args.files:
        findings += check_manifests(root, operator=args.operator)
    return report(findings, paths)


def check_operator_folders(folders, root):
    """The findings of the operator plugins in `folders`, each a plugin
    folder, and the scripts read; `None` findings when a folder holds no
    manifest."""
    for folder in folders:
        if not (folder / "plugin.toon").is_file():
            print(
                f"check-plugin-scripts: {folder} holds no plugin.toon", file=sys.stderr
            )
            return None, []
    paths = sorted(p for folder in folders for p in folder.rglob("*.sh") if p.is_file())
    findings = check_files(paths, root)
    findings += check_manifests(root, operator=True, plugins=folders)
    return findings, paths


def report(findings, paths):
    """Print `findings`; the exit status."""
    if findings is None:
        return 1
    for finding in findings:
        print(finding.render())
    if findings:
        print(f"check-plugin-scripts: {len(findings)} finding(s)", file=sys.stderr)
        return 1
    print(f"check-plugin-scripts: {len(paths)} scripts, no finding")
    return 0


if __name__ == "__main__":
    sys.exit(main())
