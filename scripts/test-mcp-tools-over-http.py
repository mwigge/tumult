#!/usr/bin/env python3
"""No script, lab or page calls a tool over HTTP that is off there.

The MCP server over HTTP starts no step. The table test of the server says
of each tool whether it starts one (tumult-mcp/src/handler/dispatch/tests/
direct_runs.rs, a row with `Runs`), and the server refuses those over HTTP.
This reads that table, so a tool that is turned off there is off here too.

Code of the demo stack talks to the server over HTTP only, so it names no
such tool at all. A page may name one, for the server over stdio. It may not
show a call of one over HTTP, nor say that the Tour or a lab calls one.
"""

import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
TABLE = ROOT / "tumult-mcp/src/handler/dispatch/tests/direct_runs.rs"
# Where the code that talks to the MCP server of a stack lies.
CODE = (
    "scripts",
    "labs",
    "demo",
    "*-lab",
    "docker",
    "deploy",
    "web/src",
    "web/live-tests",
)
KINDS = {
    ".py",
    ".sh",
    ".js",
    ".mjs",
    ".ts",
    ".svelte",
    ".html",
    ".json",
    ".yml",
    ".yaml",
}
# Pages about the demo stack and its labs: all they call is over HTTP.
STACK_PAGES = (
    "docs/get-started",
    "docs/sli-to-dora",
    "demo",
    "labs",
    "*-lab",
    "docker",
)
SKIPPED = {"node_modules", "build", ".svelte-kit", "target", "__pycache__"}
# How a call of a tool over HTTP looks in a block of code.
OVER_HTTP = re.compile(r"tools/call")
# Words of a paragraph about a caller over HTTP, and those that say that the
# tool is not for it.
CALLER = re.compile(r"\b(the tour|learn labs?|lab|over HTTP)\b", re.I)
NOT_HERE = re.compile(r"\b(refused?|off|stdio|on your machine)\b", re.I)


def off_over_http():
    """The tools that the table test says start a step."""
    text = TABLE.read_text().split("const TOOLS:", 1)[1].split("\n];", 1)[0]
    rows = re.findall(r'\(\s*"(tumult_\w+)",\s*(Runs|Never)\(', text)
    return {name for name, does in rows if does == "Runs"}, len(rows)


def named(text, tools):
    """The tools of `tools` that `text` names, sorted."""
    return sorted(tool for tool in tools if re.search(rf"\b{tool}\b", text))


def blocks(page):
    """The parts of a page: each block of code, and each paragraph or row of
    a table, with whether it is code."""
    for part in re.split(r"(^```.*?^```$)", page, flags=re.M | re.S):
        if part.startswith("```"):
            yield True, part
            continue
        for paragraph in re.split(r"\n\s*\n|\n(?=\|)", part):
            yield False, paragraph


def wrong_in_page(page, tools, *, of_the_stack=False):
    """The tools that a page shows or says are called over HTTP. A page
    `of_the_stack` tells of callers over HTTP only."""
    found = set()
    for code, text in blocks(page):
        tools_here = named(text, tools)
        if not tools_here:
            continue
        if code and OVER_HTTP.search(text):
            found.update(tools_here)
        about_http = of_the_stack or CALLER.search(text)
        if not code and about_http and not NOT_HERE.search(text):
            found.update(tools_here)
    return sorted(found)


def files(folders, kinds):
    """The files of these kinds in these folders, but built ones."""
    for folder in folders:
        for top in sorted(ROOT.glob(folder)):
            for path in sorted(top.rglob("*")):
                if SKIPPED.isdisjoint(path.parts) and path.suffix in kinds:
                    yield path


class ToolsOverHttpTests(unittest.TestCase):
    def setUp(self):
        self.tools, self.rows = off_over_http()

    def test_the_list_comes_from_the_table_of_the_server(self):
        # An empty list would let everything through.
        self.assertGreater(self.rows, 40)
        self.assertIn("tumult_run_experiment", self.tools)
        self.assertNotIn("tumult_submit_run", self.tools)

    def test_no_code_of_a_stack_names_a_tool_that_is_off_over_http(self):
        seen = 0
        for path in files(CODE, KINDS):
            if path == Path(__file__).resolve():
                continue
            seen += 1
            with self.subTest(file=path.relative_to(ROOT).as_posix()):
                self.assertEqual(named(path.read_text(), self.tools), [])
        self.assertGreater(seen, 100)

    def test_no_page_calls_a_tool_over_http_that_is_off_there(self):
        about_the_stack = set(files(STACK_PAGES, {".md"}))
        pages = {*files(("docs",), {".md"}), *about_the_stack, *ROOT.glob("*.md")}
        # The changelog and the release notes tell what was.
        old = {ROOT / "CHANGELOG.md", *(ROOT / "docs/releases").glob("*.md")}
        for path in sorted(pages - old):
            with self.subTest(page=path.relative_to(ROOT).as_posix()):
                wrong = wrong_in_page(
                    path.read_text(), self.tools, of_the_stack=path in about_the_stack
                )
                self.assertEqual(wrong, [])

    def test_the_rule_finds_a_call_over_http_and_leaves_the_rest(self):
        tools = {"tumult_run_experiment"}
        call = '```bash\ncurl http://localhost:3100/mcp -d \'{"method": "tools/call", "name": "%s"}\'\n```\n'
        for page, of_the_stack, found in (
            (call % "tumult_run_experiment", False, True),
            (call % "tumult_submit_run", False, False),
            ("The tour runs it with `tumult_run_experiment`.", False, True),
            ("Over HTTP, call `tumult_run_experiment`.", False, True),
            ("Over HTTP `tumult_run_experiment` is refused.", False, False),
            ("Over stdio, `tumult_run_experiment` runs the file.", False, False),
            ("| Tool |\n| `tumult_run_experiment` |", False, False),
            ("3. **Run**, `tumult_run_experiment`: the run itself.", True, True),
        ):
            with self.subTest(page=page):
                wrong = wrong_in_page(page, tools, of_the_stack=of_the_stack)
                self.assertEqual(bool(wrong), found)


if __name__ == "__main__":
    unittest.main()
