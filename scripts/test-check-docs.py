#!/usr/bin/env python3
"""Tests for the anchor and repository path checks of scripts/check-docs.py.
Each test writes a few pages in a git repository in a temp dir."""

import importlib.util
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("check-docs.py")
_spec = importlib.util.spec_from_file_location("check_docs", SCRIPT)
check_docs = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(check_docs)


class RepoTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        subprocess.run(["git", "init", "-q", str(self.root)], check=True)

    def write(self, path, text):
        file = self.root / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text, encoding="utf-8")


class Anchors(RepoTest):
    def errors(self):
        errors = []
        check_docs.check_anchors(errors, self.root)
        return errors

    def test_a_link_to_a_heading_of_the_page_passes(self):
        self.write(
            "docs/cli.md",
            "# CLI\n\n- [Run](#tumult-run)\n- [Env](#environment-variables)\n\n"
            "## tumult run\n\n## Environment variables\n",
        )
        self.assertEqual(self.errors(), [])

    def test_a_link_to_no_heading_of_the_page_fails(self):
        self.write("docs/cli.md", "# CLI\n\n[Run](#tumult-runs)\n\n## tumult run\n")
        self.assertEqual(
            self.errors(), ["docs/cli.md: link to a missing heading: #tumult-runs"]
        )

    def test_headings_are_read_the_way_github_and_the_site_read_them(self):
        self.write(
            "docs/standard.md",
            "[a](#tumult-run-flags) [b](#what-302-changed) [c](#step-1)"
            " [d](#a-b_c) [e](#the-store) [f](#shell)\n\n"
            "## `tumult run` flags\n\n## What 3.0.2 changed?\n\n"
            "## Step\n\n## Step\n\n## A b_c ##\n\n## The [store](store.md)\n\n"
            '<a id="shell"></a>\n',
        )
        self.assertEqual(self.errors(), [])

    def test_code_blocks_hold_no_links_and_no_headings(self):
        self.write(
            "README.md",
            "```markdown\n[Run](#nowhere)\n## Inside\n```\n\n"
            "[Inside](#inside) and `[Text](#code-span)`\n",
        )
        self.assertEqual(
            self.errors(), ["README.md: link to a missing heading: #inside"]
        )

    def test_a_link_to_a_heading_of_another_page_is_checked_on_that_page(self):
        self.write("docs/guides/run.md", "# Run\n\n## Flags\n")
        self.write(
            "docs/index.md",
            "[Flags](guides/run.md#flags) [Gone](guides/run.md#options)\n",
        )
        self.assertEqual(
            self.errors(),
            ["docs/index.md: link to a missing heading: guides/run.md#options"],
        )


class RepoPaths(RepoTest):
    def errors(self, generated=None):
        errors = []
        check_docs.check_repo_paths(errors, self.root, generated or {})
        return errors

    def test_a_backticked_path_that_exists_passes(self):
        self.write("tumult-core/src/runner/activity.rs", "")
        self.write(
            "docs/security.md",
            "See `tumult-core/src/runner/activity.rs:427`, the folder "
            "`tumult-core/src/runner/` and `tumult-core/src`.\n",
        )
        self.assertEqual(self.errors(), [])

    def test_a_backticked_path_that_does_not_exist_fails(self):
        self.write("tumult-core/src/runner/activity.rs", "")
        self.write("docs/security.md", "# A\n\nSee `tumult-core/src/runner.rs:563`.\n")
        self.assertEqual(
            self.errors(),
            [
                "docs/security.md:3: no such repository path: tumult-core/src/runner.rs:563"
            ],
        )

    def test_a_token_that_is_not_a_repository_path_is_not_checked(self):
        self.write("docs/x.md", "")
        self.write(
            "docs/guide.md",
            "`docs/*.md` `docs/{a,b}.md` `docs/<page>.md` `~/.tumult/lake.duckdb`"
            " `https://tumult.rs/docs/x` `api/runs/{id}` `GET /api/runs` `k8s/pod`"
            " `README.md`\n",
        )
        self.assertEqual(self.errors(), [])

    def test_a_path_git_ignores_fails_unless_it_is_a_generated_path(self):
        self.write(".gitignore", "web/build/\n")
        self.write("web/build/index.html", "")
        self.write("web/README.md", "Build `web/build/` first.\n")
        self.assertEqual(
            self.errors(), ["web/README.md:1: no such repository path: web/build/"]
        )
        self.assertEqual(self.errors({"web/build": "the UI build"}), [])

    def test_a_generated_path_that_no_page_names_fails(self):
        self.write("README.md", "Nothing here.\n")
        self.assertEqual(
            self.errors({"web/build": "the UI build"}),
            [
                "scripts/check-docs.py: GENERATED_PATHS lists web/build, no page names it"
            ],
        )

    def test_a_page_of_a_sub_project_may_name_its_own_paths(self):
        self.write("scripts/check-docs.py", "")
        self.write("chaos-lab/scripts/install_tumult.py", "")
        self.write("chaos-lab/docs/reference.md", "Edit `scripts/install_tumult.py`.\n")
        self.assertEqual(self.errors(), [])

    def test_dated_records_are_not_checked(self):
        self.write("tumult-core/src/lib.rs", "")
        for page in (
            "CHANGELOG.md",
            "chaos-lab/CHANGELOG.md",
            "docs/releases/1.0.md",
            "docs/blog/01-start.md",
        ):
            self.write(page, "Moved `tumult-core/src/runner.rs`.\n")
        self.assertEqual(self.errors(), [])


ROUTES = """pub const ROUTE_TABLE: &[(&str, &str, Role)] = &[
    ("GET", "/api/runs", Role::Viewer),
    (
        "POST",
        "/api/runs/{id}/approve",
        Role::Approver,
    ),
];
"""


class ApiReference(RepoTest):
    def errors(self):
        errors = []
        check_docs.check_api_reference(errors, self.root)
        return errors

    def test_a_page_with_a_row_for_each_route_and_its_role_passes(self):
        self.write("tumult-api/src/auth/route_table.rs", ROUTES)
        self.write(
            "docs/reference/http-api.md",
            "| Route | Role | What it does |\n|---|---|---|\n"
            "| `GET /api/runs` | viewer | The runs |\n"
            "| `POST /api/runs/{id}/approve` | approver | Approve a run |\n",
        )
        self.assertEqual(self.errors(), [])

    def test_a_route_with_no_row_a_wrong_role_and_an_unknown_row_fail(self):
        self.write("tumult-api/src/auth/route_table.rs", ROUTES)
        self.write(
            "docs/reference/http-api.md",
            "| `POST /api/runs/{id}/approve` | operator | Approve a run |\n"
            "| `GET /api/run` | viewer | A typo |\n",
        )
        self.assertEqual(
            self.errors(),
            [
                "docs/reference/http-api.md: no row for GET /api/runs",
                "docs/reference/http-api.md: POST /api/runs/{id}/approve needs the"
                " approver role, the page says operator",
                "docs/reference/http-api.md: GET /api/run is not in"
                " tumult-api/src/auth/route_table.rs",
            ],
        )


class DaemonSettings(RepoTest):
    def errors(self):
        errors = []
        check_docs.check_daemon_settings(errors, self.root)
        check_docs.check_daemon_metrics(errors, self.root)
        return errors

    def setUp(self):
        super().setUp()
        self.write(
            "tumult-ingest/src/config.rs",
            'var("KRONIKA_REPORT_INTERVAL"); var("KRONIKA_OTAP_MAX_ROWS");\n'
            'var("KRONIKA_ENTITY_EVENTS"); var("TUMULTD_RUN_CONCURRENCY");\n'
            'counter("tumultd_runs_started_total");\n'
            'counter("tumultd_entity_versions");\n',
        )

    def test_each_setting_and_metric_on_the_page_of_its_area_passes(self):
        self.write(
            "docs/operate/daemon-settings.md",
            "`KRONIKA_REPORT_INTERVAL` `TUMULTD_RUN_CONCURRENCY`"
            " `tumultd_runs_started_total`\n",
        )
        self.write("docs/guides/telemetry-reference.md", "`KRONIKA_OTAP_MAX_ROWS`\n")
        self.write(
            "docs/guides/entity-events.md",
            "`KRONIKA_ENTITY_EVENTS` `tumultd_entity_versions`\n",
        )
        self.assertEqual(self.errors(), [])

    def test_a_setting_or_metric_no_page_names_and_an_unknown_name_fail(self):
        self.write(
            "docs/operate/daemon-settings.md",
            "`TUMULTD_RUN_CONCURRENCY` `KRONIKA_REPORT_INTERVALS`\n",
        )
        self.write("docs/guides/telemetry-reference.md", "`KRONIKA_OTAP_MAX_ROWS`\n")
        self.write("docs/guides/entity-events.md", "`KRONIKA_ENTITY_EVENTS`\n")
        self.assertEqual(
            self.errors(),
            [
                "docs/operate/daemon-settings.md: does not name"
                " KRONIKA_REPORT_INTERVAL, a setting the code reads",
                "docs/operate/daemon-settings.md: names KRONIKA_REPORT_INTERVALS,"
                " which no code reads",
                "docs/guides/entity-events.md: does not name the metric"
                " tumultd_entity_versions",
                "docs/operate/daemon-settings.md: does not name the metric"
                " tumultd_runs_started_total",
            ],
        )


POLICY_FILE = (
    "pub struct PolicyFile {\n"
    "    /// Steps.\n"
    "    #[serde(default)]\n"
    "    pub allow_steps: Vec<AllowedStep>,\n"
    "    pub http_hosts: Vec<String>,\n"
    "}\n"
    "pub struct AllowedStep {\n"
    "    pub program: String,\n"
    "}\n"
)


GLANCE = (
    "# The file\n\n| [`allow_steps`](#allow_steps) | One step |\n"
    "| [`http_hosts`](#http_hosts) | Hosts |\n\n"
)


class ToolPolicyReference(RepoTest):
    def errors(self):
        errors = []
        check_docs.check_tool_policy_reference(errors, self.root)
        return errors

    def setUp(self):
        super().setUp()
        self.write("tumult-core/src/tool_policy/file.rs", POLICY_FILE)

    def test_a_section_for_each_list_the_reader_takes_passes(self):
        self.write(
            "docs/security/tool-policy-file.md",
            GLANCE + "## `allow_steps`\n\nText.\n\n## `http_hosts`\n",
        )
        self.assertEqual(self.errors(), [])

    def test_a_list_with_no_row_at_a_glance_fails(self):
        self.write(
            "docs/security/tool-policy-file.md",
            "# The file\n\n| [`allow_steps`](#allow_steps) | One step |\n\n"
            "## `allow_steps`\n\n## `http_hosts`\n",
        )
        self.assertEqual(
            self.errors(),
            [
                "docs/security/tool-policy-file.md: has no row at a glance for"
                " http_hosts, a list the reader of the tool policy takes"
            ],
        )

    def test_each_shipped_policy_file_is_shown_as_it_is(self):
        self.write("docker/policies/demo.toon", 'http_hosts[1]: "demo-app:8080"\n')
        self.write("docker/policies/labs.toon", "targets[1]: lab-pg\n")
        self.write(
            "docs/security/tool-policy-file.md",
            GLANCE + "## `allow_steps`\n\n## `http_hosts`\n\n"
            "`docker/policies/demo.toon`:\n\n```toon\n"
            'http_hosts[1]: "demo-app:8080"\n```\n\n'
            "`docker/policies/labs.toon`:\n\n```toon\ntargets[1]: lab-pg-old\n```\n",
        )
        self.assertEqual(
            self.errors(),
            [
                "docs/security/tool-policy-file.md: does not show"
                " docker/policies/labs.toon as the repository ships it"
            ],
        )

    def test_a_list_with_no_section_and_a_section_of_no_list_fail(self):
        self.write(
            "docs/security/tool-policy-file.md",
            GLANCE + "## `allow_steps`\n\n## `program`\n\n## `allow_hosts`\n",
        )
        self.assertEqual(
            self.errors(),
            [
                "docs/security/tool-policy-file.md: has no section for http_hosts,"
                " a list the reader of the tool policy takes",
                "docs/security/tool-policy-file.md: has a section for allow_hosts,"
                " which the reader of the tool policy does not take",
                "docs/security/tool-policy-file.md: has a section for program,"
                " which the reader of the tool policy does not take",
            ],
        )

    def test_a_reader_with_no_lists_fails(self):
        self.write("tumult-core/src/tool_policy/file.rs", "pub struct Other {}\n")
        self.write("docs/security/tool-policy-file.md", "# The file\n")
        self.assertEqual(
            self.errors(),
            [
                "scripts/check-docs.py: no PolicyFile struct in"
                " tumult-core/src/tool_policy/file.rs"
            ],
        )


def front_matter(parent, order, grand_parent=None):
    lines = ["---", "title: A page", f"parent: {parent}"]
    if grand_parent:
        lines.append(f"grand_parent: {grand_parent}")
    return "\n".join([*lines, f"nav_order: {order}", "---", "", "# A page", ""])


class NavOrders(RepoTest):
    def errors(self):
        errors = []
        check_docs.check_nav_orders(errors, self.root)
        return errors

    def test_pages_of_one_parent_with_their_own_places_pass(self):
        self.write("docs/guides/a.md", front_matter("Evidence", 2, "Guides"))
        self.write("docs/guides/b.md", front_matter("Evidence", 2.5, "Guides"))
        self.write("docs/guides/c.md", front_matter("Run", 2.5, "Guides"))
        self.write("docs/operate/d.md", front_matter("Operate", 2.5))
        self.assertEqual(self.errors(), [])

    def test_two_pages_of_one_parent_in_one_place_fail(self):
        self.write("docs/guides/a.md", front_matter("Evidence", "2.5", "Guides"))
        self.write("docs/guides/b.md", front_matter("Evidence", "2.50", "Guides"))
        self.assertEqual(
            self.errors(),
            [
                "docs/guides/b.md: nav_order 2.50 under Evidence is the place of"
                " docs/guides/a.md already"
            ],
        )


SCHEMA = "pub const CURRENT_SCHEMA_VERSION: i64 = 32;\n"


class LakeVersion(RepoTest):
    def errors(self):
        errors = []
        check_docs.check_lake_version(errors, self.root)
        return errors

    def setUp(self):
        super().setUp()
        self.write("tumult-lake/src/schema/mod.rs", SCHEMA)

    def test_pages_and_pictures_that_name_the_current_upgrade_pass(self):
        self.write(
            "docs/operate/lake.md",
            "The copy is `lake.duckdb.v28-to-v32.bak`, or `v26-to-v32.bak`.\n"
            "A 3.0.9 build wrote schema v28. A lake at v33 is refused.\n",
        )
        self.write(
            "docs/guides/data-portability.md",
            "could not copy the lake before the upgrade from schema v28 to v32\n",
        )
        self.write(
            "docs/images/3.0/diagrams/flow-lake.json",
            '{"sublabel": "v28-to-v32.bak"}\n{"sublabel": "schema v32"}\n',
        )
        self.write("docs/releases/3.0.7.md", "Writes `lake.duckdb.v26-to-v28.bak`.\n")
        self.write("docs/security/upgrade-to-3-0-7.md", "See `v26-to-v28.bak`.\n")
        self.assertEqual(self.errors(), [])

    def test_an_upgrade_or_a_picture_of_an_older_schema_fails(self):
        self.write("docs/operate/lake.md", "| Copy | `lake.duckdb.v26-to-v28.bak` |\n")
        self.write(
            "docs/guides/data-portability.md",
            "Fine.\nbefore the upgrade from schema v26 to v28, so\n",
        )
        self.write(
            "docs/images/3.0/diagrams/flow-lake.json",
            '{\n  "sublabel": "schema v28"\n}\n',
        )
        self.write("docs/index.html", "<p>schema v28</p>\n")
        self.assertEqual(
            self.errors(),
            [
                "docs/guides/data-portability.md:2: names the upgrade to schema"
                " v28, but this build upgrades a lake to v32",
                "docs/images/3.0/diagrams/flow-lake.json:2: says schema v28, but"
                " this build writes v32",
                "docs/operate/lake.md:1: names the upgrade to schema v28, but this"
                " build upgrades a lake to v32",
            ],
        )

    def test_no_schema_version_in_the_code_fails(self):
        self.write("tumult-lake/src/schema/mod.rs", "// no version\n")
        self.assertEqual(
            self.errors(),
            [
                "tumult-lake/src/schema/mod.rs: no CURRENT_SCHEMA_VERSION to check"
                " the docs against"
            ],
        )


PROPS = """part.props = vec![Property::tumult("reading", "house")];
props.push(Property::tumult(
    "exercise-types",
    t.exercise_types.join(", "),
));
part.props.push(Property::tumult("fact", fact));
"""


class OscalProps(RepoTest):
    def errors(self):
        errors = []
        check_docs.check_oscal_props(errors, self.root)
        return errors

    def page(self, props):
        self.write(
            "docs/guides/dora-exports.md",
            "# Exports\n\n`fact` in prose does not count.\n\n## Props of Tumult\n\n"
            f"| Object | Props |\n|---|---|\n| Catalog part | {props} |\n\n## Next\n",
        )

    def setUp(self):
        super().setUp()
        self.write("tumult-compliance/src/dora/oscal_catalog.rs", PROPS)

    def test_a_table_that_names_every_prop_the_exports_write_passes(self):
        self.page("`reading`, `exercise-types`, `fact`")
        self.assertEqual(self.errors(), [])

    def test_a_prop_the_table_leaves_out_fails(self):
        self.page("`reading`, `exercise-types`")
        self.assertEqual(
            self.errors(),
            [
                "docs/guides/dora-exports.md: the props table does not name fact,"
                " a prop the OSCAL exports write"
            ],
        )


GATE = """jobs:
  gate:
    env:
      TUMULT_DAEMON_TOKEN: ${{ secrets.TUMULT_DAEMON_TOKEN }}
  record:
    env:
      TUMULT_CHANGE_TOKEN: ${{ secrets.TUMULT_CHANGE_TOKEN }}
      TUMULT_GATE_TARGET: ${{ vars.TUMULT_GATE_TARGET }}
"""


class CiPrerequisites(RepoTest):
    def errors(self):
        errors = []
        check_docs.check_ci_prerequisites(errors, self.root)
        return errors

    def setUp(self):
        super().setUp()
        self.write("deploy/ci/github-gate.yml", GATE)

    def test_prerequisites_that_name_every_secret_pass(self):
        self.write(
            "deploy/ci/README.md",
            "# Gate\n\nPrerequisites:\n\n- A token (`TUMULT_DAEMON_TOKEN`);\n"
            "  a scoped token gates its environment.\n"
            "- An operator token (`TUMULT_CHANGE_TOKEN`).\n\n| File |\n",
        )
        self.assertEqual(self.errors(), [])

    def test_a_secret_named_only_further_down_the_page_fails(self):
        self.write(
            "deploy/ci/README.md",
            "# Gate\n\nPrerequisites:\n\n- A token (`TUMULT_DAEMON_TOKEN`).\n\n"
            "## Re-test\n\n- an operator token in `TUMULT_CHANGE_TOKEN`.\n",
        )
        self.assertEqual(
            self.errors(),
            [
                "deploy/ci/README.md: the prerequisites do not name"
                " TUMULT_CHANGE_TOKEN, a secret of deploy/ci/github-gate.yml"
            ],
        )


class WrongClaims(RepoTest):
    CLAIMS = (
        (
            "docs/guides/runs.md",
            "go into the lake in one write",
            "the run rows and the final state are two commits",
        ),
    )

    def errors(self):
        errors = []
        check_docs.check_wrong_claims(errors, self.root, self.CLAIMS)
        return errors

    def test_a_page_without_the_claim_passes(self):
        self.write("docs/guides/runs.md", "The run rows go in first.\n")
        self.assertEqual(self.errors(), [])

    def test_a_page_that_makes_the_claim_across_a_line_break_fails(self):
        self.write("docs/guides/runs.md", "The rows go into the lake in\none write.\n")
        self.assertEqual(
            self.errors(),
            [
                "docs/guides/runs.md: says 'go into the lake in one write', but"
                " the run rows and the final state are two commits"
            ],
        )

    def test_a_claim_of_a_page_that_is_gone_fails(self):
        self.assertEqual(
            self.errors(),
            [
                "scripts/check-docs.py: WRONG_CLAIMS names docs/guides/runs.md,"
                " which is not there"
            ],
        )


class DemoSignIn(RepoTest):
    """The demo has one password. No page names one of the old ones."""

    def errors(self):
        errors = []
        check_docs.check_demo_sign_in(errors, self.root)
        return errors

    def test_pages_with_the_one_password_pass(self):
        self.write("README.md", "Sign in as `admin` with the password `admin`.\n")
        self.write(
            "docker/docker-compose.kronika.yml",
            "KRONIKA_BOOTSTRAP_ADMIN_PASSWORD: ${DEMO_PASSWORD:-admin}\n",
        )
        self.assertEqual(self.errors(), [])

    def test_a_page_of_the_demo_that_names_another_password_fails(self):
        for words in (
            "The password is `KRONIKA_BOOTSTRAP_ADMIN_PASSWORD` in `.env`.",
            "Sign in with the password that `make demo` showed.",
            "Sign in as admin, with the password that make demo\nwrote to .env.",
            "The first sign-in asks for a new password of 12 characters.",
            "Admin gives learner a one-time password.",
            "It prints the password of `.env`.",
            "bob has the password `demo-bob-permanent-pw`.",
        ):
            for page in ("README.md", "docs/get-started/first-hour.md", "labs/a.js"):
                with self.subTest(words=words, page=page):
                    self.write(page, words + "\n")
                    self.assertEqual(len(self.errors()), 1, self.errors())
                    self.assertIn(page, self.errors()[0])
                    self.write(page, "")

    def test_a_page_of_your_own_server_may_ask_for_a_change(self):
        words = "Sign in with the one-time password, and choose a new password.\n"
        for page in ("docs/get-started/your-own-server.md", "docs/operate/a.md"):
            self.write(page, words)
        self.assertEqual(self.errors(), [])

    def test_no_file_but_a_record_names_an_old_key(self):
        text = "grep LAB_LEARNER_PASSWORD .env\n"
        for record in ("CHANGELOG.md", "docs/releases/3.1.2.md"):
            self.write(record, text)
        self.assertEqual(self.errors(), [])
        self.write("scripts/a-check.py", text)
        self.assertEqual(
            self.errors(),
            [
                "scripts/a-check.py: names LAB_LEARNER_PASSWORD, a password the"
                " demo no longer has; every person signs in with DEMO_PASSWORD"
            ],
        )


LAB_TABLE = """{
  "format": "tumult-lab-table/v1",
  "labs": [
    {"id": "tour", "path": "tour", "services": ["demo-app"]},
    {"id": "chaos", "path": "chaos", "services": ["chaos-setup", "chaos-target"]},
    {"id": "resilience", "path": "resilience", "services": [], "uses": ["chaos"]}
  ]
}
"""
LABS_COMPOSE = """services:
  chaos-setup:
    image: setup
  labs:
    image: labs
    ports:
      - "127.0.0.1:8088:8000"
  chaos-target:
    image: target
"""
CHAOS_COMPOSE = """services:
  lab:
    ports: ["127.0.0.1:${LAB_PORT:-8089}:8000"]
"""
LABS_APP = """HOSTED = {
    "tour": Lab(
        path="tour",
        title="Tour",
    ),
    "chaos": Lab(
        path="chaos",
        title="Chaos lab",
    ),
    "resilience": Lab(
        path="resilience",
        title="Resilience lab",
    ),
}
"""
LAB_ROWS = (
    "| Tour | Your first run | `127.0.0.1:8088/tour/` | `LAB=tour` | `demo-app` |",
    "| Chaos lab | One fault | `127.0.0.1:8088/chaos/`, alone on `127.0.0.1:8089`"
    " | `LAB=chaos` | `chaos-setup`, `chaos-target` |",
    "| Resilience lab | Faults under load | `127.0.0.1:8088/resilience/`"
    " | `LAB=resilience` | The targets of the Chaos lab |",
)


def readme(*rows):
    head = (
        "| Lab | What it teaches | Address | Reset | Its targets |",
        "|---|---|---|---|---|",
    )
    return "\n".join(
        ["# Tumult", "", "## Learn labs", "", *head, *rows, "", "## Next", ""]
    )


class LabTable(RepoTest):
    def setUp(self):
        super().setUp()
        self.write("labs/labs.json", LAB_TABLE)
        self.write("docker/docker-compose.labs.yml", LABS_COMPOSE)
        self.write("chaos-lab/docker-compose.yml", CHAOS_COMPOSE)
        self.write("labs/engine/labs_app.py", LABS_APP)

    def errors(self):
        errors = []
        check_docs.check_lab_table(errors, self.root)
        return errors

    def test_a_table_in_step_with_the_lab_table_and_compose_passes(self):
        self.write("README.md", readme(*LAB_ROWS))
        self.assertEqual(self.errors(), [])

    def test_a_lab_with_no_row_and_a_row_of_no_lab_fail(self):
        gone = "| Perf lab | Load | `127.0.0.1:8088/perf/` | `LAB=perf` | `shop` |"
        self.write("README.md", readme(LAB_ROWS[0], LAB_ROWS[2], gone))
        self.assertEqual(
            self.errors(),
            [
                "README.md: the learn labs table has no row for the lab chaos"
                " of labs/labs.json",
                "README.md: the learn labs table has a row for the lab perf,"
                " which labs/labs.json does not have",
            ],
        )

    def test_a_row_that_names_the_lab_another_way_than_the_shell_fails(self):
        tour = LAB_ROWS[0].replace("| Tour |", "| The tour |")
        self.write("README.md", readme(tour, *LAB_ROWS[1:]))
        self.assertEqual(
            self.errors(),
            [
                "README.md: the learn labs table calls the lab tour The tour,"
                " the labs shell calls it Tour"
            ],
        )

    def test_an_address_the_compose_file_does_not_publish_fails(self):
        self.write(
            "docker/docker-compose.labs.yml",
            LABS_COMPOSE.replace("127.0.0.1:8088:8000", "127.0.0.1:8090:8000"),
        )
        self.write("README.md", readme(*LAB_ROWS))
        self.assertEqual(
            self.errors()[:2],
            [
                "README.md: the learn labs table does not give the lab tour its"
                " address 127.0.0.1:8090/tour/",
                "README.md: the learn labs table gives the lab tour the address"
                " 127.0.0.1:8088/tour/, which is not one of that lab",
            ],
        )

    def test_a_row_with_the_path_of_another_lab_fails(self):
        tour = LAB_ROWS[0].replace("8088/tour/", "8088/chaos/")
        self.write("README.md", readme(tour, *LAB_ROWS[1:]))
        self.assertEqual(
            self.errors(),
            [
                "README.md: the learn labs table does not give the lab tour its"
                " address 127.0.0.1:8088/tour/",
                "README.md: the learn labs table gives the lab tour the address"
                " 127.0.0.1:8088/chaos/, which is not one of that lab",
            ],
        )

    def test_the_lab_that_also_runs_alone_gives_that_address_too(self):
        self.write(
            "chaos-lab/docker-compose.yml",
            CHAOS_COMPOSE.replace(":-8089}", ":-8099}"),
        )
        self.write("README.md", readme(*LAB_ROWS))
        self.assertEqual(
            self.errors(),
            [
                "README.md: the learn labs table does not give the lab chaos its"
                " address 127.0.0.1:8099",
                "README.md: the learn labs table gives the lab chaos the address"
                " 127.0.0.1:8089, which is not one of that lab",
            ],
        )

    def test_targets_other_than_those_of_the_lab_table_fail(self):
        chaos = LAB_ROWS[1].replace("`chaos-setup`, ", "")
        self.write("README.md", readme(LAB_ROWS[0], chaos, LAB_ROWS[2]))
        self.assertEqual(
            self.errors(),
            [
                "README.md: the learn labs table gives the lab chaos the targets"
                " chaos-target, labs/labs.json gives it chaos-setup, chaos-target"
            ],
        )

    def test_a_lab_on_the_targets_of_other_labs_names_those_labs(self):
        resilience = LAB_ROWS[2].replace("the Chaos lab", "other labs")
        self.write("README.md", readme(*LAB_ROWS[:2], resilience))
        self.assertEqual(
            self.errors(),
            [
                "README.md: the learn labs table does not say that the lab"
                " resilience uses the targets of the Chaos lab"
            ],
        )

    def test_a_readme_with_no_learn_labs_table_fails(self):
        self.write("README.md", "# Tumult\n\n## Learn labs\n\nSoon.\n")
        self.assertEqual(
            self.errors(),
            ["README.md: the section Learn labs has no table of the labs"],
        )


if __name__ == "__main__":
    unittest.main()
