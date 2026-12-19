#!/usr/bin/env python3
"""Tests for scripts/check-kronika-pages.py. Each test writes a small web UI,
its route table, the index page and the pages it links in a temp dir, then
breaks one of them."""

import importlib.util
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("check-kronika-pages.py")
_spec = importlib.util.spec_from_file_location("check_kronika_pages", SCRIPT)
kronika = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(kronika)

API = """\
async function get<T>(path: string): Promise<T> {
    const resp = await fetch(path);
    return (await resp.json()) as T;
}

export const api = {
    me: () => get<Me>('/api/me'),

    logout: () => send<Ok>('POST', '/api/auth/logout', {}),

    login: (name: string) => send<Me>('POST', '/api/auth/login', { name }),

    overview: (range: string) => get<Overview>(`/api/overview?range=${range}`),

    run: (id: string) => get<Run>(`/api/runs/${encodeURIComponent(id)}`),

    stopRun: (id: string) =>
        send<Ok>('POST', `/api/runs/${encodeURIComponent(id)}/stop`, {}),

    scoreTree: () => get<Tree>('/api/scores/tree'),

    dora: (lei = '') => get<Dora>(`/api/dora${lei ? `?lei=${lei}` : ''}`),

    ask: async (question: string) => {
        const resp = await fetch('/api/ask', {
            method: 'POST',
            body: JSON.stringify({ question }),
        });
        return resp.json();
    },
};
"""

TONE = """\
export const RUN_TONE: Readonly<Record<string, Tone>> = {
    completed: 'ok',
    deviated: 'fail',
    failed: 'fail',
    halted: 'fail',
    aborted: 'neutral',
    interrupted: 'neutral',
};
"""

ROUTE_TABLE = """\
pub const ROUTE_TABLE: &[(&str, &str, Role)] = &[
    ("GET", "/api/overview", Role::Viewer),
    ("GET", "/api/runs/{id}", Role::Viewer),
    (
        "POST",
        "/api/runs/{id}/stop",
        Role::Operator,
    ),
    ("GET", "/api/scores/tree", Role::Viewer),
    ("GET", "/api/dora", Role::Viewer),
    ("POST", "/api/ask", Role::Viewer),
    ("GET", "/api/me", Role::Viewer),
    ("POST", "/api/auth/login", Role::Viewer),
    ("POST", "/api/auth/logout", Role::Viewer),
];
"""

MIDDLEWARE = """\
    let is_login = method == "POST" && path == "/api/auth/login";
    let is_me = method == "GET" && path == "/api/me";
"""

COLOURS = """\
| Colour | Run ended as | What it means |
|---|---|---|
| Green | `completed` | A pass. |
| Red | `deviated`, `failed`, `halted` | A fail. |
| Grey | `aborted`, `interrupted` | No evidence. |
"""

ASK_ROW = "| `/ask` | What does the lake say? | Viewer | [Ask](kronika-runs.md#ask) |\n"

INDEX = f"""\
# Krönika pages

Every page also calls `GET /api/me`, and `POST /api/auth/logout` when you
sign out. What every page shares is in [Shared](kronika-shared.md).

## Every page of the app

| Route | What it answers | Role to read it | Page |
|---|---|---|---|
| `/` | How did the runs go? | Viewer | [Overview](kronika-evidence.md#overview) |
| `/scores` | What is the score? | Viewer | [Scores](kronika-evidence.md#scores) |
| `/scores?view=dora` | What evidence is there for DORA? | Viewer | [DORA](kronika-evidence.md#dora) |
| `/runs/{{id}}` | How is this run going? | Viewer | [Run detail](kronika-runs.md#run-detail) |
{ASK_ROW}| `/login` | Who are you? | Anyone | [Login](kronika-runs.md#login) |
"""

SHARED = f"""\
# What every page shares

## Colours of a run

{COLOURS}
## Time ranges

A range is in the URL.
"""

EVIDENCE = """\
# Evidence pages

## Pages

### Overview

Route `/`. Cards and charts.

| Part | What it shows | Data from |
|---|---|---|
| Cards | Counts of runs | `GET /api/overview` |

- **API:** `GET /api/overview`.

### Scores

Route `/scores`. The score tree.

- **API:** `GET /api/scores/tree`.

### DORA

Route `/scores?view=dora`. The DORA heatmap.

- **API:** `GET /api/dora`.
"""

RUNS = """\
# Runs pages

## Pages

### Run detail

Route `/runs/{id}`. The run and its stop button.

- **API:** `GET /api/runs/{id}`,
  `POST /api/runs/{id}/stop`.

### Ask

Route `/ask`; old `/question` links open it. Ask a question.

- **API:** `POST /api/ask`.

### Login

Route `/login`. Sign in.

- **API:** `POST /api/auth/login`.
"""

DOCS = {
    "docs/reference/kronika-pages.md": INDEX,
    "docs/reference/kronika-shared.md": SHARED,
    "docs/reference/kronika-evidence.md": EVIDENCE,
    "docs/reference/kronika-runs.md": RUNS,
}


class RepoTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.write("web/src/lib/api.ts", API)
        self.write("web/src/lib/tone.ts", TONE)
        self.write("tumult-api/src/auth/route_table.rs", ROUTE_TABLE)
        self.write("tumult-api/src/auth/middleware.rs", MIDDLEWARE)
        self.write(
            "web/src/routes/+layout.svelte",
            "<script>\n    import { api } from '#lib/api.js';\n"
            "    api.me();\n    const out = () => api.logout();\n</script>\n",
        )
        self.write(
            "web/src/routes/+page.svelte",
            "<script>\n    import { api } from '#lib/api.js';\n"
            "    api.overview('7d');\n</script>\n",
        )
        self.write(
            "web/src/routes/scores/+page.svelte",
            "<script>\n    import { api } from '$lib/api';\n"
            "    api.scoreTree();\n    api.dora();\n</script>\n",
        )
        self.write(
            "web/src/routes/runs/[id]/+page.svelte",
            "<script>\n    import { api } from '#lib/api.js';\n"
            "    import Stop from '#lib/components/Stop.svelte';\n"
            "    api.run(id);\n</script>\n",
        )
        self.write(
            "web/src/lib/components/Stop.svelte",
            "<script>\n    import { api } from '../api.js';\n"
            "    import { label } from './labels.js';\n"
            "    const stop = () => api.stopRun(id);\n</script>\n",
        )
        self.write("web/src/lib/components/labels.ts", "export const label = 'Stop';\n")
        self.write(
            "web/src/routes/ask/+page.svelte",
            "<script>\n    import { api } from '#lib/api.js';\n"
            "    api.ask(question);\n</script>\n",
        )
        self.write(
            "web/src/routes/ask/page.test.ts",
            "import { api } from '#lib/api.js';\napi.overview('1h');\n",
        )
        self.write(
            "web/src/routes/login/+page.svelte",
            "<script>\n    import { api } from '#lib/api.js';\n"
            "    api.login(name);\n</script>\n",
        )
        for path, text in DOCS.items():
            self.write(path, text)

    def write(self, path, text):
        file = self.root / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text, encoding="utf-8")

    def edit(self, path, old, new):
        file = self.root / path
        text = file.read_text(encoding="utf-8")
        self.assertEqual(text.count(old), 1, old)
        file.write_text(text.replace(old, new), encoding="utf-8")

    def edit_page(self, old, new):
        """Edit the one docs page that holds `old`."""
        holders = [
            path
            for path in DOCS
            if old in (self.root / path).read_text(encoding="utf-8")
        ]
        self.assertEqual(len(holders), 1, old)
        self.edit(holders[0], old, new)

    def failures(self):
        return kronika.check(self.root)


class Calls(RepoTest):
    def test_a_page_that_lists_every_call_of_its_route_passes(self):
        self.assertEqual(self.failures(), [])

    def test_a_call_the_block_does_not_list_fails(self):
        self.edit_page("- **API:** `GET /api/overview`.", "- **API:** none.")
        self.assertEqual(
            self.failures(),
            [
                ("Overview", "missing", "GET /api/overview"),
                ("Overview", "table-call", "GET /api/overview"),
            ],
        )

    def test_a_listed_call_the_page_does_not_make_fails(self):
        self.edit_page("`POST /api/ask`.", "`POST /api/ask`, `GET /api/runs`.")
        self.assertEqual(self.failures(), [("Ask", "not-called", "GET /api/runs")])

    def test_a_call_in_an_imported_component_counts_for_the_page(self):
        self.edit_page(",\n  `POST /api/runs/{id}/stop`.", ".")
        self.assertEqual(
            self.failures(), [("Run detail", "missing", "POST /api/runs/{}/stop")]
        )

    def test_a_call_written_over_two_lines_counts_for_the_page(self):
        self.edit(
            "web/src/routes/+page.svelte",
            "    api.overview('7d');\n",
            "    api.overview('7d');\n    load(\n        api\n"
            "            .run(id)\n            .then((r) => r),\n    );\n",
        )
        self.assertEqual(self.failures(), [("Overview", "missing", "GET /api/runs/{}")])

    def test_the_method_of_a_direct_fetch_is_read_from_its_options(self):
        self.edit_page("`POST /api/ask`.", "`GET /api/ask`.")
        self.assertEqual(
            self.failures(),
            [
                ("Ask", "missing", "POST /api/ask"),
                ("Ask", "not-called", "GET /api/ask"),
            ],
        )

    def test_two_blocks_on_one_route_folder_are_checked_as_one(self):
        self.edit_page("- **API:** `GET /api/dora`.", "- **API:** none.")
        self.assertEqual(
            self.failures(), [("Scores + DORA", "missing", "GET /api/dora")]
        )

    def test_a_test_file_in_a_route_folder_is_not_part_of_the_page(self):
        self.write(
            "web/src/routes/ask/+page.svelte",
            "<script>\n    import { api } from '#lib/api.js';\n"
            "    api.ask(question);\n    api.overview('1h');\n</script>\n",
        )
        self.assertEqual(self.failures(), [("Ask", "missing", "GET /api/overview")])

    def test_a_route_with_no_folder_fails(self):
        self.edit_page("Route `/ask`;", "Route `/question/ask`;")
        self.edit_page("| `/ask` |", "| `/question/ask` |")
        self.assertEqual(
            self.failures(),
            [
                ("index", "unlisted", "/ask"),
                ("Ask", "no-route", "/question/ask"),
                ("Ask", "not-called", "POST /api/ask"),
            ],
        )

    def test_a_call_of_the_layout_must_be_named_before_the_first_section(self):
        self.edit_page("Every page also calls `GET /api/me`, and", "Every page")
        self.assertEqual(self.failures(), [("intro", "layout-call", "GET /api/me")])

    def test_a_client_function_whose_endpoint_cannot_be_read_fails(self):
        self.edit(
            "web/src/lib/api.ts",
            "    me: () =>",
            "    health: () => get<Health>(HEALTH_PATH),\n\n    me: () =>",
        )
        self.assertEqual(self.failures(), [("api.ts", "no-endpoint", "health")])

    def test_pages_with_no_page_blocks_fail(self):
        self.write("docs/reference/kronika-evidence.md", "# Evidence pages\n")
        self.write("docs/reference/kronika-runs.md", "# Runs pages\n")
        found = self.failures()
        self.assertIn(("pages", "no-blocks", "no `### Page` with a route"), found)
        self.assertIn(("/ask", "no-block", "kronika-runs.md"), found)


class Index(RepoTest):
    def test_a_page_of_the_app_with_no_row_in_the_index_fails(self):
        self.edit_page(ASK_ROW, "")
        self.assertEqual(
            self.failures(),
            [("index", "unlisted", "/ask"), ("Ask", "not-indexed", "/ask")],
        )

    def test_a_row_whose_page_holds_no_block_of_its_route_fails(self):
        self.edit_page("[Ask](kronika-runs.md#ask)", "[Ask](kronika-evidence.md#ask)")
        self.assertEqual(self.failures(), [("/ask", "no-block", "kronika-evidence.md")])

    def test_a_block_on_a_page_the_index_does_not_link_is_not_read(self):
        self.write("docs/reference/kronika-other.md", RUNS)
        self.write("docs/reference/kronika-runs.md", "# Runs pages\n")
        found = self.failures()
        self.assertIn(("/ask", "no-block", "kronika-runs.md"), found)
        self.assertIn(("/login", "no-block", "kronika-runs.md"), found)

    def test_an_endpoint_in_the_table_of_a_block_must_be_listed_too(self):
        self.edit_page(
            "| Cards | Counts of runs | `GET /api/overview` |",
            "| Cards | Counts of runs | `GET /api/overview`, `GET /api/runs/{id}` |",
        )
        self.assertEqual(
            self.failures(), [("Overview", "table-call", "GET /api/runs/{}")]
        )


class Roles(RepoTest):
    def test_a_role_above_the_route_table_fails(self):
        self.edit_page(
            "| How is this run going? | Viewer |",
            "| How is this run going? | Operator |",
        )
        self.assertEqual(
            self.failures(),
            [("/runs/{id}", "role", "Operator on the page, Viewer in the route table")],
        )

    def test_the_highest_role_of_the_reads_of_a_page_is_its_role(self):
        self.edit(
            "tumult-api/src/auth/route_table.rs",
            '("GET", "/api/dora", Role::Viewer)',
            '("GET", "/api/dora", Role::Admin)',
        )
        self.assertEqual(
            self.failures(),
            [
                ("/scores", "role", "Viewer on the page, Admin in the route table"),
                (
                    "/scores?view=dora",
                    "role",
                    "Viewer on the page, Admin in the route table",
                ),
            ],
        )

    def test_a_page_with_no_read_takes_the_lowest_role_of_its_calls(self):
        self.edit_page(
            "| What does the lake say? | Viewer |",
            "| What does the lake say? | Anyone |",
        )
        self.assertEqual(
            self.failures(),
            [("/ask", "role", "Anyone on the page, Viewer in the route table")],
        )

    def test_a_route_the_middleware_lets_through_is_open_to_anyone(self):
        self.edit_page("| Who are you? | Anyone |", "| Who are you? | Viewer |")
        self.assertEqual(
            self.failures(),
            [("/login", "role", "Viewer on the page, Anyone in the route table")],
        )

    def test_an_endpoint_not_in_the_route_table_needs_admin(self):
        self.edit(
            "tumult-api/src/auth/route_table.rs",
            '    ("GET", "/api/overview", Role::Viewer),\n',
            "",
        )
        self.assertEqual(
            self.failures(),
            [("/", "role", "Viewer on the page, Admin in the route table")],
        )


class Colours(RepoTest):
    def test_a_run_ending_in_the_row_of_another_colour_fails(self):
        self.edit_page("`failed`, `halted` |", "`failed` |")
        self.edit_page(
            "`aborted`, `interrupted` |", "`aborted`, `interrupted`, `halted` |"
        )
        self.assertEqual(
            self.failures(),
            [
                (
                    "Colours of a run",
                    "colour",
                    "halted: Red in tone.ts, Grey on the page",
                )
            ],
        )

    def test_a_run_ending_missing_from_the_table_fails(self):
        self.edit_page("`aborted`, `interrupted` |", "`aborted` |")
        self.assertEqual(
            self.failures(),
            [
                (
                    "Colours of a run",
                    "colour",
                    "interrupted: Grey in tone.ts, not on the page",
                )
            ],
        )

    def test_a_status_that_is_not_a_run_ending_fails(self):
        self.edit_page(
            "`aborted`, `interrupted` |", "`aborted`, `interrupted`, `queued` |"
        )
        self.assertEqual(
            self.failures(),
            [("Colours of a run", "colour", "queued: on the page, not in tone.ts")],
        )

    def test_a_status_in_two_rows_fails(self):
        self.edit_page("| Green | `completed` |", "| Green | `completed`, `halted` |")
        self.assertEqual(
            self.failures(),
            [("Colours of a run", "colour", "halted: in more than one row")],
        )

    def test_a_page_with_no_colour_table_fails(self):
        self.edit_page(COLOURS, "")
        self.assertEqual(
            self.failures(),
            [("Colours of a run", "colour", "no row of the table names a run ending")],
        )

    def test_a_colour_table_on_a_page_the_index_does_not_link_is_not_read(self):
        self.edit_page(" What every page shares is in [Shared](kronika-shared.md).", "")
        self.assertEqual(
            self.failures(),
            [("Colours of a run", "colour", "no row of the table names a run ending")],
        )


class Command(RepoTest):
    def run_script(self):
        return subprocess.run(
            [sys.executable, str(SCRIPT), "--root", str(self.root)],
            capture_output=True,
            text=True,
        )

    def test_the_command_passes_quietly_on_pages_that_agree(self):
        result = self.run_script()
        self.assertEqual((result.returncode, result.stdout), (0, ""))

    def test_the_command_names_each_failure_and_exits_one(self):
        self.edit_page("- **API:** `GET /api/overview`.", "- **API:** none.")
        result = self.run_script()
        self.assertEqual(result.returncode, 1)
        self.assertIn("Overview: missing: GET /api/overview", result.stdout)


if __name__ == "__main__":
    unittest.main()
