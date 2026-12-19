#!/usr/bin/env python3
"""Unit tests for check-plugin-scripts.py (the lint for the bundled scripts)."""

import importlib.util
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("check-plugin-scripts.py")
ROOT = SCRIPT.resolve().parent.parent


def load_checker():
    spec = importlib.util.spec_from_file_location("check_plugin_scripts", SCRIPT)
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


checker = load_checker()


def rules(source):
    """The rules that `source` breaks, in order."""
    return [rule for _, rule, _ in checker.check_source(source)]


class EvalTests(unittest.TestCase):
    def test_eval_is_found(self):
        self.assertEqual(rules('eval "$CMD"\n'), ["eval"])
        self.assertEqual(rules("if true; then eval x; fi\n"), ["eval"])

    def test_eval_in_text_or_a_comment_is_not_code(self):
        self.assertEqual(rules('echo "eval x"\n# eval x\necho evaluate\n'), [])


class ShellCTests(unittest.TestCase):
    def test_code_with_a_variable_is_found(self):
        for source in [
            'sh -c "$CMD"\n',
            'sh -c "date; $CMD"\n',
            "bash -c $CMD\n",
            'x=$(sh -c "${TUMULT_X}")\n',
            "sh -c 'a'\"$B\"\n",
        ]:
            self.assertEqual(rules(source), ["shell-c-variable"], source)

    def test_fixed_code_with_values_after_it_passes(self):
        for source in [
            'sh -c \'echo "$1"\' sh "$X"\n',
            'docker exec "$C" sh -c "cat /proc/net/dev"\n',
            'setsid sh -c \'exec timeout "$1" sh -c \'"\'"\'echo "$0"\'"\'"\' "$2"\' a b c\n',
        ]:
            self.assertEqual(rules(source), [], source)


class SplitTests(unittest.TestCase):
    def test_a_split_value_without_set_f_is_found(self):
        for source in [
            "for X in ${LIST}; do :; done\n",
            "for X in a $LIST; do :; done\n",
            "set -- ${LINE}\n",
        ]:
            self.assertEqual(rules(source), ["split-without-set-f"], source)

    def test_a_split_after_set_f_or_of_fixed_words_or_in_quotes_passes(self):
        for source in [
            "set -f\nfor X in ${LIST}; do :; done\n",
            "for X in a b c; do :; done\n",
            'for X in "${LIST}"; do :; done\n',
            'set -- "$@" --out x\n',
            "# for X in ${LIST}\n",
        ]:
            self.assertEqual(rules(source), [], source)


class ValueTests(unittest.TestCase):
    def test_an_unquoted_value_is_found(self):
        for source in [
            "kill $TUMULT_PID\n",
            "[ -z ${TUMULT_NAME} ] || exit 1\n",
            'echo "a" ${TUMULT_X:-b}\n',
        ]:
            self.assertEqual(rules(source), ["unquoted-value"], source)

    def test_a_quoted_value_or_an_assignment_passes(self):
        for source in [
            'kill "$TUMULT_PID"\n',
            'X="${TUMULT_X:-a b}"\n',
            "X=${TUMULT_X:-1}\n",
            "echo '$TUMULT_X'\n",
            "# $TUMULT_X\n",
        ]:
            self.assertEqual(rules(source), [], source)


class RemoveTests(unittest.TestCase):
    def test_a_recursive_remove_is_found(self):
        for source in [
            'rm -r "$D"\n',
            'rm -rf "$D"\n',
            'rm -fR "$D"\n',
            'rm -f -r "$D"\n',
            'rm --recursive "$D"\n',
            'find "$D" -name x -delete\n',
        ]:
            self.assertEqual(rules(source), ["recursive-remove"], source)

    def test_a_plain_remove_passes(self):
        self.assertEqual(rules('rm -f "$F"\nrmdir "$D"\necho "rm -rf /"\n'), [])


class PackageManagerTests(unittest.TestCase):
    def test_a_package_manager_is_found(self):
        for source in [
            "apt-get install -y stress-ng\n",
            "sudo apt install x\n",
            "pip install x\n",
            "if true; then brew install k6; fi\n",
        ]:
            self.assertEqual(rules(source), ["package-manager"], source)

    def test_a_package_manager_named_in_a_message_passes(self):
        self.assertEqual(rules('echo "Install with: apt install stress-ng" >&2\n'), [])
        self.assertEqual(rules("aptly=1\nreport x\n"), [])


class DownloadTests(unittest.TestCase):
    def test_a_download_into_a_shell_is_found(self):
        for source in [
            "curl -fsSL https://example.invalid/i.sh | sh\n",
            "wget -qO- https://example.invalid/i.sh | sudo bash\n",
        ]:
            self.assertEqual(rules(source), ["download-and-run"], source)

    def test_a_download_that_is_then_run_is_found(self):
        source = 'curl -o "$T/x" https://example.invalid/x\nchmod +x "$T/x"\n'
        self.assertEqual(rules(source), ["download-and-run"])
        source = 'wget -O "$T/x.sh" https://example.invalid/x\nsh "$T/x.sh"\n'
        self.assertEqual(rules(source), ["download-and-run"])

    def test_a_download_that_is_only_read_passes(self):
        self.assertEqual(rules('curl -fsS "$URL" | grep -c ok\n'), [])


class FileTests(unittest.TestCase):
    def test_the_bundled_scripts_pass(self):
        result = subprocess.run(
            [sys.executable, "-I", str(SCRIPT)],
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_a_finding_names_the_file_the_line_and_the_rule(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            script = root / "plugins" / "p" / "a.sh"
            script.parent.mkdir(parents=True)
            script.write_text("#!/bin/sh\nset -eu\neval x\n", encoding="utf-8")
            result = subprocess.run(
                [sys.executable, "-I", str(SCRIPT), "--root", str(root)],
                capture_output=True,
                text=True,
                check=False,
            )
        self.assertEqual(result.returncode, 1)
        self.assertEqual(
            result.stdout.strip(), "plugins/p/a.sh:3: eval: eval runs its words as code"
        )

    def test_a_tree_with_no_script_fails(self):
        with tempfile.TemporaryDirectory() as folder:
            result = subprocess.run(
                [sys.executable, "-I", str(SCRIPT), "--root", folder],
                capture_output=True,
                text=True,
                check=False,
            )
        self.assertEqual(result.returncode, 1)


if __name__ == "__main__":
    unittest.main()
