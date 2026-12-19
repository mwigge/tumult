#!/usr/bin/env python3
"""Tests for scripts/check-lake-docs.py. Each test writes a small catalog,
a meanings file and reference pages in a temp dir, then breaks one of them."""

import importlib.util
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("check-lake-docs.py")
ROOT = SCRIPT.resolve().parent.parent
_spec = importlib.util.spec_from_file_location("check_lake_docs", SCRIPT)
lake_docs = importlib.util.module_from_spec(_spec)
sys.modules[_spec.name] = lake_docs
_spec.loader.exec_module(lake_docs)

CATALOG = """\
# The catalog of a fresh lake.
table experiments
column experiments 1 experiment_id VARCHAR NOT NULL
column experiments 2 status VARCHAR NOT NULL DEFAULT 'completed'
column experiments 3 attrs MAP(VARCHAR, VARCHAR) NULL
constraint experiments PRIMARY KEY(experiment_id)
table schema_meta
column schema_meta 1 key VARCHAR NOT NULL
column schema_meta 2 value VARCHAR NOT NULL
index idx_experiments_id on experiments | CREATE UNIQUE INDEX idx ON experiments(experiment_id);
view run_roots | SELECT experiment_id FROM experiments
view column run_roots 1 experiment_id VARCHAR
schema_meta version 34
"""

MEANINGS = """\
[experiments]
page = "runs"
row = "A run of an experiment."

[experiments.columns]
experiment_id = { meaning = "The id of the run.", example = "b09beb93" }
status = { meaning = "How the run ended: a | b.", example = "completed" }
attrs = { meaning = "More attributes.", example = "" }

[run_roots]
page = "runs"
row = "The root of each run."

[run_roots.columns]
experiment_id = { meaning = "The id of the run.", example = "b09beb93" }

[schema_meta]
page = "schema"
row = "A setting of the lake."

[schema_meta.columns]
key = { meaning = "The name of the setting.", example = "version" }
value = { meaning = "Its value.", example = "34" }
"""

PAGE = """\
---
title: Runs
---

# Runs

Some words.

{start}
{end}

More words.
""".format(start=lake_docs.START, end=lake_docs.END)


class Tree:
    """A small repository in a temp dir."""

    def __init__(self):
        self._dir = tempfile.TemporaryDirectory()
        self.root = Path(self._dir.name)
        self.write(lake_docs.CATALOG, CATALOG)
        self.write(lake_docs.MEANINGS, MEANINGS)
        self.write(lake_docs.PAGES / "runs.md", PAGE)
        self.write(lake_docs.PAGES / "schema.md", PAGE)

    def close(self):
        self._dir.cleanup()

    def write(self, relative, text):
        path = self.root / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")

    def read(self, relative):
        return (self.root / relative).read_text(encoding="utf-8")

    def replace(self, relative, old, new):
        text = self.read(relative)
        if text.count(old) != 1:
            raise AssertionError(f"{old!r} is not once in {relative}")
        self.write(relative, text.replace(old, new))

    def generate(self):
        problems = lake_docs.write_pages(self.root)
        if problems:
            raise AssertionError([problem.render() for problem in problems])

    def rules(self):
        return sorted(
            (finding.rule, finding.detail) for finding in lake_docs.check(self.root)
        )


class CatalogTests(unittest.TestCase):
    def test_a_table_has_its_columns_in_order_with_type_null_and_default(self):
        schema = lake_docs.read_catalog(CATALOG)
        table = schema["experiments"]
        self.assertEqual(table.kind, "table")
        self.assertEqual(list(table.columns), ["experiment_id", "status", "attrs"])
        self.assertEqual(table.columns["attrs"].type, "MAP(VARCHAR, VARCHAR)")
        self.assertFalse(table.columns["experiment_id"].nullable)
        self.assertTrue(table.columns["attrs"].nullable)
        self.assertEqual(table.columns["status"].default, "'completed'")

    def test_a_view_has_the_columns_of_its_view_column_lines(self):
        schema = lake_docs.read_catalog(CATALOG)
        view = schema["run_roots"]
        self.assertEqual(view.kind, "view")
        self.assertEqual(view.columns["experiment_id"].type, "VARCHAR")

    def test_index_constraint_and_meta_lines_add_no_relation(self):
        schema = lake_docs.read_catalog(CATALOG)
        self.assertEqual(sorted(schema), ["experiments", "run_roots", "schema_meta"])

    def test_a_line_it_cannot_read_stops_the_check(self):
        with self.assertRaises(ValueError):
            lake_docs.read_catalog("column experiments one experiment_id\n")


class WriteTests(unittest.TestCase):
    def setUp(self):
        self.tree = Tree()

    def tearDown(self):
        self.tree.close()

    def test_the_pages_get_a_section_for_each_relation_of_the_page(self):
        self.tree.generate()
        page = self.tree.read(lake_docs.PAGES / "runs.md")
        self.assertIn("## `experiments`", page)
        self.assertIn("## `run_roots`", page)
        self.assertNotIn("## `schema_meta`", page)
        self.assertIn("A view.", page)
        self.assertIn("Some words.", page)
        self.assertIn("More words.", page)

    def test_a_row_shows_type_null_meaning_and_example(self):
        self.tree.generate()
        page = self.tree.read(lake_docs.PAGES / "runs.md")
        self.assertIn(
            "| `experiment_id` | `VARCHAR` | no | The id of the run. | `b09beb93` |",
            page,
        )
        self.assertIn(
            "| `attrs` | `MAP(VARCHAR, VARCHAR)` | yes | More attributes. |  |", page
        )

    def test_a_default_is_added_to_the_meaning_and_a_pipe_is_escaped(self):
        self.tree.generate()
        page = self.tree.read(lake_docs.PAGES / "runs.md")
        self.assertIn(
            "| `status` | `VARCHAR` | no | How the run ended: a \\| b. "
            "Default `'completed'`. | `completed` |",
            page,
        )

    def test_writing_twice_gives_the_same_pages(self):
        self.tree.generate()
        first = self.tree.read(lake_docs.PAGES / "runs.md")
        self.tree.generate()
        self.assertEqual(self.tree.read(lake_docs.PAGES / "runs.md"), first)

    def test_a_column_with_no_meaning_is_not_written(self):
        self.tree.replace(
            lake_docs.MEANINGS,
            'attrs = { meaning = "More attributes.", example = "" }\n',
            "",
        )
        problems = lake_docs.write_pages(self.tree.root)
        self.assertEqual(
            [(p.rule, p.detail) for p in problems],
            [("no-meaning", "experiments.attrs")],
        )

    def test_a_meaning_of_a_column_not_in_the_schema_is_not_written(self):
        self.tree.replace(
            lake_docs.MEANINGS,
            "[experiments.columns]\n",
            '[experiments.columns]\nghost = { meaning = "Gone.", example = "" }\n',
        )
        problems = lake_docs.write_pages(self.tree.root)
        self.assertEqual(
            [(p.rule, p.detail) for p in problems],
            [("unknown-meaning", "experiments.ghost")],
        )

    def test_a_relation_with_no_meaning_is_not_written(self):
        self.tree.replace(
            lake_docs.CATALOG,
            "table schema_meta\n",
            "table spans\ncolumn spans 1 ts_ns BIGINT NOT NULL\ntable schema_meta\n",
        )
        problems = lake_docs.write_pages(self.tree.root)
        self.assertEqual(
            [(p.rule, p.detail) for p in problems], [("no-meaning", "spans")]
        )

    def test_a_page_with_no_markers_is_not_written(self):
        self.tree.write(lake_docs.PAGES / "schema.md", "# Schema\n")
        problems = lake_docs.write_pages(self.tree.root)
        self.assertEqual([p.rule for p in problems], ["no-markers"])


class CheckTests(unittest.TestCase):
    def setUp(self):
        self.tree = Tree()
        self.tree.generate()

    def tearDown(self):
        self.tree.close()

    def test_pages_written_from_the_schema_pass(self):
        self.assertEqual(self.tree.rules(), [])

    def test_a_table_of_the_schema_missing_from_the_pages_fails(self):
        self.tree.replace(
            lake_docs.CATALOG,
            "table schema_meta\n",
            "table spans\ncolumn spans 1 ts_ns BIGINT NOT NULL\ntable schema_meta\n",
        )
        self.assertIn(("missing-table", "spans"), self.tree.rules())

    def test_a_view_of_the_schema_missing_from_the_pages_fails(self):
        self.tree.replace(
            lake_docs.CATALOG,
            "schema_meta version 34\n",
            "view dr_tests | SELECT 1 AS x\nview column dr_tests 1 x INTEGER\n"
            "schema_meta version 34\n",
        )
        self.assertIn(("missing-table", "dr_tests"), self.tree.rules())

    def test_a_table_on_the_pages_but_not_in_the_schema_fails(self):
        self.tree.replace(
            lake_docs.CATALOG,
            "table schema_meta\ncolumn schema_meta 1 key VARCHAR NOT NULL\n"
            "column schema_meta 2 value VARCHAR NOT NULL\n",
            "",
        )
        self.assertIn(("unknown-table", "schema_meta"), self.tree.rules())

    def test_a_column_of_the_schema_missing_from_the_pages_fails(self):
        self.tree.replace(
            lake_docs.CATALOG,
            "constraint experiments",
            "column experiments 4 reason VARCHAR NULL\nconstraint experiments",
        )
        self.assertIn(("missing-column", "experiments.reason"), self.tree.rules())

    def test_a_column_of_a_view_missing_from_the_pages_fails(self):
        self.tree.replace(
            lake_docs.CATALOG,
            "view column run_roots 1 experiment_id VARCHAR\n",
            "view column run_roots 1 experiment_id VARCHAR\n"
            "view column run_roots 2 journal_only BOOLEAN\n",
        )
        self.assertIn(("missing-column", "run_roots.journal_only"), self.tree.rules())

    def test_a_column_on_the_pages_but_not_in_the_schema_fails(self):
        self.tree.replace(
            lake_docs.CATALOG,
            "column experiments 3 attrs MAP(VARCHAR, VARCHAR) NULL\n",
            "",
        )
        self.assertIn(("unknown-column", "experiments.attrs"), self.tree.rules())

    def test_a_type_that_differs_fails(self):
        self.tree.replace(
            lake_docs.CATALOG,
            "column schema_meta 2 value VARCHAR NOT NULL",
            "column schema_meta 2 value BIGINT NOT NULL",
        )
        self.assertIn(
            (
                "type-differs",
                "schema_meta.value: VARCHAR on the page, BIGINT in the schema",
            ),
            self.tree.rules(),
        )

    def test_a_type_changed_by_hand_on_the_page_fails(self):
        self.tree.replace(
            lake_docs.PAGES / "schema.md",
            "| `value` | `VARCHAR` |",
            "| `value` | `TEXT` |",
        )
        self.assertIn(
            (
                "type-differs",
                "schema_meta.value: TEXT on the page, VARCHAR in the schema",
            ),
            self.tree.rules(),
        )

    def test_a_table_on_two_pages_fails(self):
        runs = self.tree.read(lake_docs.PAGES / "runs.md")
        section = runs[runs.index("## `experiments`") : runs.index("## `run_roots`")]
        self.tree.replace(lake_docs.PAGES / "schema.md", "More words.", section)
        self.assertIn(("twice", "experiments"), self.tree.rules())

    def test_a_meaning_edited_on_the_page_and_not_in_the_source_fails(self):
        self.tree.replace(
            lake_docs.PAGES / "runs.md", "More attributes.", "Other attributes."
        )
        self.assertEqual(self.tree.rules(), [("stale", "docs/reference/lake/runs.md")])

    def test_a_meaning_edited_in_the_source_and_not_written_fails(self):
        self.tree.replace(lake_docs.MEANINGS, "More attributes.", "Other attributes.")
        self.assertEqual(self.tree.rules(), [("stale", "docs/reference/lake/runs.md")])

    def test_a_finding_names_the_file_and_line(self):
        self.tree.replace(
            lake_docs.PAGES / "schema.md",
            "| `value` | `VARCHAR` |",
            "| `value` | `TEXT` |",
        )
        found = [
            f.render()
            for f in lake_docs.check(self.tree.root)
            if f.rule == "type-differs"
        ]
        self.assertEqual(len(found), 1)
        self.assertRegex(
            found[0], r"^docs/reference/lake/schema\.md:\d+: type-differs: "
        )


class CommandTests(unittest.TestCase):
    def run_script(self, *args):
        return subprocess.run(
            [sys.executable, "-B", str(SCRIPT), *args],
            capture_output=True,
            text=True,
            check=False,
        )

    def test_the_command_exits_1_on_a_finding_and_0_when_clean(self):
        tree = Tree()
        try:
            written = self.run_script("--root", str(tree.root), "--write")
            self.assertEqual(written.returncode, 0, written.stdout + written.stderr)
            clean = self.run_script("--root", str(tree.root))
            self.assertEqual(clean.returncode, 0, clean.stdout + clean.stderr)
            tree.replace(
                lake_docs.CATALOG,
                "column schema_meta 2 value VARCHAR NOT NULL",
                "column schema_meta 2 value BIGINT NOT NULL",
            )
            broken = self.run_script("--root", str(tree.root))
            self.assertEqual(broken.returncode, 1)
            self.assertIn("type-differs", broken.stdout)
        finally:
            tree.close()

    def test_the_repository_passes(self):
        result = self.run_script("--root", str(ROOT))
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)


if __name__ == "__main__":
    unittest.main()
