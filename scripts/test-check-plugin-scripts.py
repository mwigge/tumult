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


class ProgramTests(unittest.TestCase):
    def test_a_value_used_as_a_program_is_found(self):
        for source in [
            '"$TOOL" --version\n',
            "$TOOL run\n",
            'exec "$X"\n',
            'if true; then "${CMD}" a; fi\n',
            'set -- "$X" a\n"$@"\n',
            "x=1; $(cat f)\n",
        ]:
            self.assertIn("value-as-program", rules(source), source)

    def test_a_value_as_a_word_of_a_fixed_program_passes(self):
        for source in [
            'k6 run "$@" "$S"\n',
            'X="$Y"\n',
            '[ -n "$X" ] && echo "$X"\n',
            'case "$X" in a) ;; esac\n',
            'N="$(wc -l < "$F")"\n',
        ]:
            self.assertEqual(rules(source), [], source)


class ReadingTests(unittest.TestCase):
    def test_what_the_scan_reads_as_text_or_as_fixed(self):
        for source in [
            'R=docker\n[ -x /usr/bin/podman ] && R=podman\n"$R" ps\n',
            'validate_enum "T" "${R}" "docker podman"\n"${R}" ps\n',
            'echo "$(( $(date +%s) * 1000 ))"\n',
            'X="$(printf \'%s\' "${TUMULT_A}")"\necho "$X"\n',
            'cat <<EOF\n{"a":"${TUMULT_A}"} $TUMULT_A\nEOF\n',
            'case "\n$(list)\n" in *x*) ;; esac\n',
            'printf \'%s\' a \\\n    "$(json_text "$X")"\n',
        ]:
            self.assertEqual(rules(source), [], source)


class PipeTests(unittest.TestCase):
    def test_a_pipe_into_a_shell_is_found(self):
        for source in [
            "printf '%s' \"$X\" | sh\n",
            "cat f | /bin/sh\n",
            "cat f | env sh\n",
            "cat f | bash -s\n",
            'bash -lc "$X"\n',
        ]:
            self.assertIn("pipe-into-shell", rules(source), source)

    def test_a_pipe_into_another_program_passes(self):
        self.assertEqual(rules("cat f | sha256sum\ncat f | shasum\n"), [])


class SourceTests(unittest.TestCase):
    def test_a_file_named_by_a_value_is_found(self):
        for source in ['. "$X"\n', "source $F\n", '. "${DIR}/lib.sh"\n']:
            self.assertEqual(rules(source), ["source-variable"], source)

    def test_a_file_of_the_plugin_passes(self):
        for source in [
            '. "$(dirname "$0")/../../lib/validate.sh"\n',
            'SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"\n. "${SCRIPT_DIR}/../lib/x.sh"\n',
        ]:
            self.assertEqual(rules(source), [], source)


class TrapTests(unittest.TestCase):
    def test_trap_code_with_a_value_is_found(self):
        for source in ['trap "rm -f $F" EXIT\n', "trap $X INT\n", 'trap "$X" TERM\n']:
            self.assertEqual(rules(source), ["trap-variable"], source)

    def test_trap_with_fixed_code_passes(self):
        for source in ["trap cleanup INT TERM\n", "trap 'rm -f \"$F\"' EXIT\n"]:
            self.assertEqual(rules(source), [], source)


class ProgramTextTests(unittest.TestCase):
    def test_a_value_in_the_text_of_a_program_is_found(self):
        for source in [
            'awk "BEGIN { print $X }"\n',
            'awk -F: "{ print \\$$N }" f\n',
            'sed "s/a/$X/" f\n',
            "sed 's/a/b/e' f\n",
            'perl -e "$X"\n',
            'python3 -c "print($X)"\n',
        ]:
            self.assertEqual(rules(source), ["value-in-program-text"], source)

    def test_fixed_program_text_with_values_after_it_passes(self):
        for source in [
            "awk -v x=\"$X\" 'BEGIN { print x }'\n",
            "awk '{ print $1 }' \"$F\"\n",
            "sed 's/a/b/' \"$F\"\n",
            "python3 -c 'import sys; print(sys.argv[1])' \"$X\"\n",
        ]:
            self.assertEqual(rules(source), [], source)


class AbsoluteTests(unittest.TestCase):
    def test_a_package_manager_by_path_or_rmdir_p_is_found(self):
        self.assertEqual(
            rules("/usr/bin/apt-get install x\n"),
            ["package-manager", "program-by-path"],
        )
        self.assertEqual(rules('rmdir -p "$D"\n'), ["recursive-remove"])

    def test_a_download_saved_then_run_by_its_path_is_found(self):
        source = 'curl -o "$T/x" https://example.invalid/x\n"$T/x"\n'
        self.assertIn("download-and-run", rules(source))
        source = "curl -o ./x https://example.invalid/x\n./x\n"
        self.assertIn("download-and-run", rules(source))


class CopyTests(unittest.TestCase):
    def test_an_unquoted_copy_of_a_value_is_found(self):
        for source in [
            'X="${TUMULT_X:-a}"\necho $X\n',
            "X=$TUMULT_X\n[ -n ${X} ]\n",
        ]:
            self.assertEqual(rules(source), ["unquoted-value"], source)

    def test_a_quoted_copy_or_a_split_after_set_f_passes(self):
        for source in [
            'X="${TUMULT_X:-a}"\necho "$X"\n',
            'set -f\nL="${TUMULT_L}"\nfor I in ${L}; do :; done\n',
        ]:
            self.assertEqual(rules(source), [], source)


class PatternsBackTests(unittest.TestCase):
    def test_set_plus_f_before_a_split_is_found(self):
        source = "set -f\nset +f\nfor X in ${LIST}; do :; done\n"
        self.assertEqual(rules(source), ["split-without-set-f"])
        source = "for X in ${LIST}; do :; done\nset -f\n"
        self.assertEqual(rules(source), ["split-without-set-f"])


class RunnerTests(unittest.TestCase):
    def test_a_value_as_the_program_of_a_runner_is_found(self):
        for source in [
            'env "$X" a\n',
            "env A=1 B=2 $X\n",
            'timeout 5 "$X"\n',
            'timeout -s KILL "$D" "$X" a\n',
            'nice -n 5 "$X"\n',
            'nohup "$X" &\n',
            'setsid "$X"\n',
            'xargs -0 "$X" < f\n',
            'find . -name x -exec "$X" {} +\n',
            "find . -execdir $X {} ;\n",
        ]:
            self.assertIn("value-as-program", rules(source), source)

    def test_a_fixed_program_of_a_runner_passes(self):
        for source in [
            'timeout "$D" sleep 1\n',
            'env LC_ALL=C sort "$F"\n',
            'nice -n 5 gzip "$F"\n',
            'find "$D" -name x -exec cat {} +\n',
            'xargs -0 rm -f -- < "$F"\n',
        ]:
            self.assertEqual(rules(source), [], source)


class InnerCodeTests(unittest.TestCase):
    def test_a_value_as_a_program_or_eval_in_the_code_of_sh_c_is_found(self):
        for source, rule in [
            ('sh -c \'"$1" a\' sh "$X"\n', "value-as-program"),
            ('sh -c \'exec "$@"\' sh "$X"\n', "value-as-program"),
            ('sh -c \'eval "$1"\' sh "$X"\n', "eval"),
            ("bash -c 'x=1; eval $0' \"$X\"\n", "eval"),
        ]:
            self.assertIn(rule, rules(source), source)

    def test_fixed_code_of_sh_c_passes(self):
        for source in [
            'sh -c \'exec timeout "$1" sleep 2\' sh "$D"\n',
            'sh -c \'echo $$ >> "$0"; exec timeout "$1" dd if=/dev/zero of=/dev/null\' f 5\n',
        ]:
            self.assertEqual(rules(source), [], source)


class AwkTests(unittest.TestCase):
    def test_awk_that_starts_a_command_a_value_names_is_found(self):
        for source in [
            "awk 'BEGIN { system(ARGV[1]) }' \"$X\"\n",
            "awk -v c=\"$X\" 'BEGIN { system(c) }'\n",
            "awk -v c=\"$X\" 'BEGIN { while ((c | getline line) > 0) print line }'\n",
            "awk -v c=\"$X\" '{ print | c }' f\n",
            "awk '{ print $0 | ARGV[2] }' f \"$X\"\n",
        ]:
            self.assertEqual(rules(source), ["awk-runs-a-value"], source)

    def test_awk_that_starts_fixed_commands_or_none_passes(self):
        for source in [
            "awk 'BEGIN { system(\"date\") }'\n",
            "awk 'BEGIN { \"date\" | getline d; print d }'\n",
            "awk '{ print | \"sort\" }' f\n",
            "awk '{ print $1 }' \"$F\"\n",
            "awk 'NR > 1 { n++ } END { print n+0 }' f\n",
        ]:
            self.assertEqual(rules(source), [], source)


class HeredocShellTests(unittest.TestCase):
    def test_a_here_document_with_an_expansion_into_a_shell_is_found(self):
        for source in [
            "sh <<EOF\necho $X\nEOF\n",
            "bash -s <<-END\n\techo $(cat f)\nEND\n",
            'ssh_shell=1\ndash << EOF\n"$X" a\nEOF\n',
        ]:
            self.assertEqual(rules(source), ["heredoc-into-shell"], source)

    def test_a_quoted_here_document_or_one_into_another_program_passes(self):
        for source in [
            "sh <<'EOF'\necho $X\nEOF\n",
            'cat <<EOF\n{"a": "$X"}\nEOF\n',
            "sh <<EOF\necho fixed\nEOF\n",
        ]:
            self.assertEqual(rules(source), [], source)


class FullPathTests(unittest.TestCase):
    def test_a_program_by_its_full_path_is_found(self):
        for source in [
            "/usr/bin/id\n",
            "x=$(/bin/date)\n",
            "if /usr/sbin/ss -t; then :; fi\n",
            "exec /usr/local/bin/k6 run\n",
            "timeout 5 /usr/bin/stress-ng\n",
        ]:
            self.assertIn("program-by-path", rules(source), source)

    def test_a_path_as_an_argument_passes(self):
        for source in [
            "[ -x /usr/bin/podman ] && echo y\n",
            "cat /proc/net/dev\n",
            "dd if=/dev/zero of=/dev/null count=1\n",
            '. "$(dirname "$0")/../lib/x.sh"\n',
        ]:
            self.assertEqual(rules(source), [], source)


class SplitOfACopyTests(unittest.TestCase):
    def test_a_copy_split_after_set_f_on_one_line_passes(self):
        source = 'Y="$TUMULT_X"; set -f; for a in $Y; do :; done\n'
        self.assertEqual(rules(source), [], source)
        source = 'Y="$TUMULT_X"; for a in $Y; do :; done\n'
        self.assertIn("unquoted-value", rules(source), source)


def plugin_tree(folder, manifest, scripts):
    """A tree with one plugin of `manifest` and `scripts` (path to text)."""
    root = Path(folder)
    plugin = root / "plugins" / "p"
    plugin.mkdir(parents=True)
    (plugin / "plugin.toon").write_text(manifest, encoding="utf-8")
    for path, text in scripts.items():
        (plugin / path).parent.mkdir(parents=True, exist_ok=True)
        (plugin / path).write_text(text, encoding="utf-8")
    return root


def manifest_rules(manifest, scripts):
    """The rules the manifest and the scripts of one plugin break."""
    with tempfile.TemporaryDirectory() as folder:
        root = plugin_tree(folder, manifest, scripts)
        return [(f.rule, f.detail) for f in checker.check_manifests(root)]


ONE_ARGUMENT = """name: p
actions[1]:
  - name: hang
    script: actions/hang.sh
    arguments[1]:
      - name: redis_host
        type: text
"""


class ArgumentTests(unittest.TestCase):
    def test_a_declared_argument_is_read_by_its_script_or_a_file_it_sources(self):
        read = {"actions/hang.sh": 'H="${TUMULT_REDIS_HOST:-x}"\n'}
        self.assertEqual(manifest_rules(ONE_ARGUMENT, read), [])
        sourced = {
            "actions/hang.sh": 'SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"\n'
            '. "${SCRIPT_DIR}/../lib/r.sh"\n',
            "lib/r.sh": 'H="${TUMULT_REDIS_HOST:-x}"\n',
        }
        self.assertEqual(manifest_rules(ONE_ARGUMENT, sourced), [])

    def test_an_argument_no_script_reads_is_found(self):
        unread = {"actions/hang.sh": "echo hang\n# TUMULT_REDIS_HOST is the host\n"}
        self.assertEqual(
            manifest_rules(ONE_ARGUMENT, unread),
            [
                (
                    "unread-argument",
                    "hang declares redis_host; its scripts never read TUMULT_REDIS_HOST",
                )
            ],
        )

    def test_a_mention_that_expands_nothing_is_no_read(self):
        for text in [
            "echo hang # TUMULT_REDIS_HOST is the host\n",
            'validate_host "TUMULT_REDIS_HOST" "x"\n',
            'echo "host: ${TUMULT_REDIS_HOST:-}"\n',
            "printf '%s\\n' \"$TUMULT_REDIS_HOST\"\n",
            'log_info "$TUMULT_REDIS_HOST"\n',
            "X='$TUMULT_REDIS_HOST'\n",
        ]:
            self.assertEqual(
                [
                    rule
                    for rule, _ in manifest_rules(
                        ONE_ARGUMENT, {"actions/hang.sh": text}
                    )
                ],
                ["unread-argument"],
                text,
            )
        for text in [
            'H="${TUMULT_REDIS_HOST:-x}"\n',
            'redis-cli -h "$TUMULT_REDIS_HOST" ping\n',
            "H=$(printf '%s' \"$TUMULT_REDIS_HOST\")\n",
        ]:
            self.assertEqual(
                manifest_rules(ONE_ARGUMENT, {"actions/hang.sh": text}), [], text
            )

    def test_a_script_run_or_sourced_without_exec_is_followed_too(self):
        manifest = ONE_ARGUMENT.replace("actions[1]:", "actions[2]:") + (
            "  - name: old-hang\n    script: actions/old.sh\n"
        )
        for runs in [
            'sh "$(dirname "$0")/hang.sh"\n',
            '. "$(dirname "$0")/hang.sh"\n',
            'bash "${SCRIPT_DIR}/hang.sh" "$@"\n',
        ]:
            scripts = {
                "actions/hang.sh": 'H="${TUMULT_REDIS_HOST:-x}"\n',
                "actions/old.sh": runs,
            }
            self.assertEqual(
                manifest_rules(manifest, scripts),
                [
                    (
                        "exec-at-defaults",
                        "old-hang runs actions/hang.sh and does not declare redis_host",
                    )
                ],
                runs,
            )

    def test_a_script_that_runs_another_declares_each_argument_of_the_other(self):
        manifest = ONE_ARGUMENT.replace("actions[1]:", "actions[2]:") + (
            "  - name: old-hang\n    script: actions/old.sh\n"
        )
        scripts = {
            "actions/hang.sh": 'H="${TUMULT_REDIS_HOST:-x}"\n',
            "actions/old.sh": 'exec sh "$(dirname "$0")/hang.sh" "$@"\n',
        }
        self.assertEqual(
            manifest_rules(manifest, scripts),
            [
                (
                    "exec-at-defaults",
                    "old-hang runs actions/hang.sh and does not declare redis_host",
                )
            ],
        )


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


BUNDLED_FORMS = """name: p
actions[1]:
  - name: drop
    script: actions/drop.sh
    on_a_service: listed
    entry_names: database
    arguments[2]:
      - name: database
        type: text
      - name: host
        type: text
        target: host
        absent: all
"""


class OperatorPluginTests(unittest.TestCase):
    def test_an_operator_plugin_may_not_use_a_form_for_bundled_functions_only(self):
        scripts = {"actions/drop.sh": 'D="${TUMULT_DATABASE}"; H="${TUMULT_HOST}"\n'}
        with tempfile.TemporaryDirectory() as folder:
            root = plugin_tree(folder, BUNDLED_FORMS, scripts)
            bundled = [f.rule for f in checker.check_manifests(root)]
            operator = [
                (f.line, f.rule, f.detail)
                for f in checker.check_manifests(root, operator=True)
            ]
            result = subprocess.run(
                [sys.executable, "-I", str(SCRIPT), "--root", folder, "--operator"],
                capture_output=True,
                text=True,
                check=False,
            )
        self.assertEqual(bundled, [])
        fix = (
            "it is for the bundled functions only. Mark the function "
            "on_a_service: listed and take the value as a checked argument"
        )
        self.assertEqual(
            operator,
            [
                (6, "bundled-only-form", f"drop uses entry_names: {fix}"),
                (13, "bundled-only-form", f"drop uses absent: all: {fix}"),
            ],
        )
        self.assertEqual(result.returncode, 1)
        self.assertIn("plugins/p/plugin.toon:6: bundled-only-form", result.stdout)

    def test_an_operator_plugin_folder_is_checked_by_its_path(self):
        manifest = BUNDLED_FORMS.replace("absent: all", 'absent: "all"').replace(
            "    entry_names: database\n", ""
        )
        scripts = {
            "actions/drop.sh": 'D="${TUMULT_DATABASE}"; H="${TUMULT_HOST}"\neval "$D"\n'
        }
        with tempfile.TemporaryDirectory() as folder:
            plugin = plugin_tree(folder, manifest, scripts) / "plugins" / "p"
            result = subprocess.run(
                [sys.executable, "-I", str(SCRIPT), "--operator", str(plugin)],
                capture_output=True,
                text=True,
                check=False,
            )
            empty = Path(folder) / "empty"
            empty.mkdir()
            nothing = subprocess.run(
                [sys.executable, "-I", str(SCRIPT), "--operator", str(empty)],
                capture_output=True,
                text=True,
                check=False,
            )
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("plugin.toon:12: bundled-only-form", result.stdout)
        self.assertIn('drop uses absent: "all"', result.stdout)
        self.assertIn("drop.sh:2: eval", result.stdout)
        self.assertEqual(nothing.returncode, 1)
        self.assertIn("holds no plugin.toon", nothing.stderr)


if __name__ == "__main__":
    unittest.main()
