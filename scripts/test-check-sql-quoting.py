#!/usr/bin/env python3
"""Unit tests for check-sql-quoting.py (the guard for bound values)."""

import importlib.util
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("check-sql-quoting.py")
ROOT = SCRIPT.resolve().parent.parent


def load_checker():
    spec = importlib.util.spec_from_file_location("check_sql_quoting", SCRIPT)
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


checker = load_checker()


def lines(source):
    """The lines of the findings for `source`, in order."""
    return [finding.line for finding in checker.check_source(source)]


class SourceTests(unittest.TestCase):
    def test_a_char_quote_doubled_into_sql_is_found(self):
        source = "fn f(id: &str) -> String {\n    format!(\"id = '{}'\", id.replace('\\'', \"''\"))\n}\n"
        self.assertEqual(lines(source), [2])

    def test_a_string_quote_doubled_into_sql_is_found(self):
        source = 'let s = name.replace("\'", "\'\'");\n'
        self.assertEqual(lines(source), [1])

    def test_spaces_inside_the_call_do_not_hide_it(self):
        source = "let s = name.replace( '\\'' ,\n  \"''\" );\n"
        self.assertEqual(lines(source), [1])

    def test_a_bound_value_passes(self):
        source = 'reader.query_json_rows_bound("SELECT * FROM users WHERE id = ?", &[id])?;\n'
        self.assertEqual(lines(source), [])

    def test_another_replace_passes(self):
        source = "let s = name.replace('\\'', \"&#39;\");\nlet t = s.replace('%', \"\\\\%\");\n"
        self.assertEqual(lines(source), [])

    def test_a_comment_is_not_code(self):
        source = "// a value used to be quoted with .replace('\\'', \"''\")\n/* .replace(\"'\", \"''\") */\n"
        self.assertEqual(lines(source), [])

    def test_a_string_that_names_the_call_is_not_code(self):
        source = "let doc = \"never write .replace('\\\\'', '') by hand\";\n"
        self.assertEqual(lines(source), [])


class TestCodeTests(unittest.TestCase):
    def test_a_test_module_is_skipped(self):
        source = "#[cfg(test)]\nmod tests {\n    fn q(s: &str) -> String { s.replace('\\'', \"''\") }\n}\n"
        self.assertEqual(lines(source), [])

    def test_code_after_a_test_item_is_checked(self):
        source = (
            "#[cfg(test)]\nfn q(s: &str) -> String { s.replace('\\'', \"''\") }\n"
            "fn r(s: &str) -> String { s.replace('\\'', \"''\") }\n"
        )
        self.assertEqual(lines(source), [3])

    def test_test_paths_are_recognised(self):
        self.assertTrue(checker.is_test_path(Path("tumult-lake/tests/a.rs")))
        self.assertTrue(checker.is_test_path(Path("tumult-lake/src/tests.rs")))
        self.assertTrue(checker.is_test_path(Path("tumult-perf/benches/a.rs")))
        self.assertFalse(checker.is_test_path(Path("tumult-lake/src/auth.rs")))


class TreeTests(unittest.TestCase):
    def write(self, root, relative, text):
        path = root / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")

    def test_an_allowed_file_passes_and_others_fail(self):
        quoting = "fn q(s: &str) -> String { s.replace('\\'', \"''\") }\n"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.write(root, "a/src/path.rs", quoting)
            self.write(root, "b/src/lib.rs", quoting)
            self.write(root, "b/tests/it.rs", quoting)
            self.write(root, "target/debug/build.rs", quoting)
            findings = checker.check_tree(root, allowed={"a/src/path.rs": "a path"})
        self.assertEqual(
            [(f.path.as_posix(), f.rule) for f in findings],
            [("b/src/lib.rs", "hand-quoting")],
        )

    def test_an_allowed_file_without_hand_quoting_is_stale(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.write(root, "a/src/path.rs", "fn f() {}\n")
            findings = checker.check_tree(root, allowed={"a/src/path.rs": "a path"})
        self.assertEqual(
            [(f.path.as_posix(), f.rule) for f in findings],
            [("a/src/path.rs", "stale-allow")],
        )

    def test_every_allowed_file_names_its_reason(self):
        for path, reason in checker.ALLOWED.items():
            self.assertTrue(reason.strip(), path)

    def test_the_cli_fails_on_a_finding_and_passes_without_one(self):
        with tempfile.TemporaryDirectory() as tmp:
            bad = Path(tmp) / "bad.rs"
            bad.write_text("let s = v.replace('\\'', \"''\");\n", encoding="utf-8")
            good = Path(tmp) / "good.rs"
            good.write_text("let s = v;\n", encoding="utf-8")
            failed = subprocess.run(
                [sys.executable, str(SCRIPT), str(bad)],
                capture_output=True,
                text=True,
                check=False,
            )
            passed = subprocess.run(
                [sys.executable, str(SCRIPT), str(good)],
                capture_output=True,
                text=True,
                check=False,
            )
        self.assertEqual(failed.returncode, 1, failed.stdout)
        self.assertIn("bad.rs:1: hand-quoting", failed.stdout)
        self.assertEqual(passed.returncode, 0, passed.stdout)

    def test_the_workspace_quotes_no_value_by_hand(self):
        findings = checker.check_tree(ROOT)
        self.assertEqual([f.render() for f in findings], [])


if __name__ == "__main__":
    unittest.main()
