#!/usr/bin/env python3
"""Unit tests for check-toon-reader.py (the guard for the one TOON reader)."""

import importlib.util
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("check-toon-reader.py")


def load_checker():
    spec = importlib.util.spec_from_file_location("check_toon_reader", SCRIPT)
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


checker = load_checker()


class CallTests(unittest.TestCase):
    def test_a_call_and_an_import_of_either_version_are_found(self):
        source = "use toon_format::decode;\nfn f() {\n    toon_format_05::decode_default(t)\n}\n"
        self.assertEqual(checker.calls_in(source), [1, 3])

    def test_test_items_comments_and_text_are_not(self):
        source = (
            '// toon_format::x\nconst A: &str = "toon_format";\n'
            "#[cfg(test)]\nmod tests {\n    fn f() { toon_format::decode(t) }\n}\n"
        )
        self.assertEqual(checker.calls_in(source), [])


class ManifestTests(unittest.TestCase):
    def test_a_dependency_is_found_under_any_name_and_on_any_target(self):
        for manifest in (
            {"dependencies": {"toon-format": "0.7"}},
            {"dependencies": {"other": {"package": "toon-format"}}},
            {"build-dependencies": {"toon-format-05": {"workspace": True}}},
            {"target": {"cfg(unix)": {"dependencies": {"toon-format": "0.7"}}}},
        ):
            self.assertTrue(checker.takes_library(manifest), manifest)

    def test_a_dev_dependency_is_not(self):
        manifest = {
            "dev-dependencies": {"toon-format": "0.7"},
            "dependencies": {"serde": "1"},
        }
        self.assertFalse(checker.takes_library(manifest))


class TreeTests(unittest.TestCase):
    def test_the_reader_and_test_files_may_call_the_library_and_no_other_file(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            for path in (
                "tumult-core/src/toon.rs",
                "tumult-cli/src/dispatch_tests.rs",
                "tumult-cli/tests/run.rs",
                "tumult-cli/src/run.rs",
            ):
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_text("use toon_format::decode;\n")
            for crate in ("tumult-core", "tumult-cli"):
                (root / crate / "Cargo.toml").write_text(
                    '[dependencies]\ntoon-format = "0.7"\n'
                )
            self.assertEqual(
                checker.check_tree(root),
                [
                    "tumult-cli/src/run.rs:1: library-call: use tumult_core::toon",
                    "tumult-cli/Cargo.toml:0: library-dependency: only tumult-core takes toon-format",
                ],
            )

    def test_this_repository_has_one_reader(self):
        self.assertEqual(checker.main([]), 0)


if __name__ == "__main__":
    unittest.main()
