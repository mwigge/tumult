#!/usr/bin/env python3
"""Tests for scripts/check-doc-density.py. Each test writes a small page in a
temp dir and checks what the script reports for it."""

import importlib.util
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("check-doc-density.py")
_spec = importlib.util.spec_from_file_location("check_doc_density", SCRIPT)
check_doc_density = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(check_doc_density)

DIAGRAM = "![The model](../images/3.0/diagrams/model.svg)\n"
TABLE = "| Field | Meaning |\n|---|---|\n| id | The key |\n"
SHOT = "<!-- Screenshot to come: docs/images/a.png, the page. -->\n"


def words(count):
    """A paragraph of `count` words."""
    return " ".join(["word"] * count) + "\n"


class PageTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir = Path(tmp.name)

    def page(self, text):
        path = self.dir / "page.md"
        path.write_text(text, encoding="utf-8")
        return path

    def rules(self, text, max_words=300):
        path = self.page(text)
        return [rule for _, rule, _ in check_doc_density.check(path, max_words)]


class Diagram(PageTest):
    def test_a_page_with_no_diagram_is_reported(self):
        self.assertEqual(self.rules(TABLE + words(10)), ["no-diagram"])

    def test_an_svg_image_counts_as_a_diagram(self):
        self.assertEqual(self.rules(DIAGRAM + TABLE), [])

    def test_a_mermaid_block_counts_as_a_diagram(self):
        text = "```mermaid\nflowchart LR\n  a --> b\n```\n" + TABLE
        self.assertEqual(self.rules(text), [])

    def test_an_html_image_of_the_diagrams_folder_counts_as_a_diagram(self):
        text = '<img src="/images/3.0/diagrams/flow.svg" alt="Flow">\n' + TABLE
        self.assertEqual(self.rules(text), [])

    def test_a_screenshot_is_not_a_diagram(self):
        text = "![The page](../images/3.0/screenshots/page.png)\n" + TABLE
        self.assertEqual(self.rules(text), ["no-diagram"])

    def test_a_diagram_in_a_code_block_does_not_count(self):
        text = "```markdown\n" + DIAGRAM + "```\n" + TABLE
        self.assertEqual(self.rules(text), ["no-diagram"])


class Table(PageTest):
    def test_a_page_with_no_table_is_reported(self):
        self.assertEqual(self.rules(DIAGRAM + words(10)), ["no-table"])

    def test_a_pipe_line_without_a_separator_is_not_a_table(self):
        self.assertEqual(self.rules(DIAGRAM + "| a | b |\n"), ["no-table"])

    def test_a_table_in_a_code_block_does_not_count(self):
        text = DIAGRAM + "```\n" + TABLE + "```\n"
        self.assertEqual(self.rules(text), ["no-table"])

    def test_an_aligned_separator_counts(self):
        text = DIAGRAM + "| a | b |\n| :--- | ---: |\n| 1 | 2 |\n"
        self.assertEqual(self.rules(text), [])


class Dense(PageTest):
    def test_a_run_over_the_limit_is_reported(self):
        self.assertEqual(self.rules(DIAGRAM + TABLE + words(301)), ["dense"])

    def test_a_run_at_the_limit_passes(self):
        self.assertEqual(self.rules(DIAGRAM + TABLE + words(300)), [])

    def test_the_run_counts_words_across_paragraphs_and_headings(self):
        text = DIAGRAM + TABLE + words(200) + "\n## Next\n\n" + words(200)
        self.assertEqual(self.rules(text), ["dense"])

    def test_each_kind_of_break_resets_the_run(self):
        breaks = [
            DIAGRAM,
            TABLE,
            SHOT,
            "```bash\ntumult run x.toon\n```\n",
            '<img src="a.png" alt="A">\n',
            "![A shot](a.png)\n",
        ]
        for brk in breaks:
            with self.subTest(brk=brk):
                text = DIAGRAM + TABLE + words(200) + brk + words(200)
                self.assertEqual(self.rules(text), [])

    def test_a_screenshot_marker_over_two_lines_is_a_break(self):
        marker = "<!-- Screenshot to come:\n docs/images/a.png, the page. -->\n"
        text = DIAGRAM + TABLE + words(200) + marker + words(200)
        self.assertEqual(self.rules(text), [])

    def test_a_plain_comment_is_not_a_break(self):
        text = DIAGRAM + TABLE + words(200) + "<!-- a note -->\n" + words(200)
        self.assertEqual(self.rules(text), ["dense"])

    def test_words_in_code_tables_and_comments_are_not_prose(self):
        code = "```\n" + words(400) + "```\n"
        comment = "<!--\n" + words(400) + "-->\n"
        table = "| a |\n|---|\n| " + words(400).strip() + " |\n"
        self.assertEqual(self.rules(DIAGRAM + code + comment + table), [])

    def test_front_matter_is_not_prose(self):
        text = "---\ntitle: " + words(400) + "---\n" + DIAGRAM + TABLE
        self.assertEqual(self.rules(text), [])

    def test_the_report_names_the_line_where_the_run_starts(self):
        path = self.page(DIAGRAM + TABLE + "\n" + words(301))
        found = check_doc_density.check(path, 300)
        self.assertEqual(len(found), 1)
        self.assertIn("line 6", found[0][2])
        self.assertIn("301 words", found[0][2])

    def test_a_lower_limit_can_be_set(self):
        self.assertEqual(self.rules(DIAGRAM + TABLE + words(60), 50), ["dense"])


class Command(PageTest):
    def run_script(self, *paths):
        return subprocess.run(
            [sys.executable, "-B", str(SCRIPT), *map(str, paths)],
            capture_output=True,
            text=True,
            check=False,
        )

    def test_a_good_page_exits_zero(self):
        result = self.run_script(self.page(DIAGRAM + TABLE))
        self.assertEqual(result.returncode, 0, result.stdout)

    def test_a_bad_page_exits_one_and_names_the_file_and_rule(self):
        path = self.page(words(10))
        result = self.run_script(path)
        self.assertEqual(result.returncode, 1)
        self.assertIn(f"{path}: no-diagram:", result.stdout)
        self.assertIn(f"{path}: no-table:", result.stdout)

    def test_a_missing_page_exits_two(self):
        result = self.run_script(self.dir / "gone.md")
        self.assertEqual(result.returncode, 2)


if __name__ == "__main__":
    unittest.main()
