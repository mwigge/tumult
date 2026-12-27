#!/usr/bin/env python3
"""Tests for scripts/docs-shots: the list of the docs pictures, the step that
puts them in the docs, and the seed that stack.py reads. The last class
checks the list of this repository."""

import json
import re
import sys
import tempfile
import time
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[1]
FOLDER = ROOT / "scripts/docs-shots"
sys.path.insert(0, str(FOLDER))
import cast  # noqa: E402
import shots  # noqa: E402
import stack  # noqa: E402

import demo  # noqa: E402

FILE = "docs/images/3.1.2/screenshots/a.png"
COMMENT = f"<!-- Screenshot to come: {FILE}, the page\nof a run. -->"


def page_shot(**keys):
    return {"name": "a", "group": "docs", "route": "/runs", "shows": ["h1"], **keys}


def faults_of(shot, source='<h1 id="x"> data-testid="run-scope" Approve'):
    return list(shots.entry_faults(shot, source))


class Docs(unittest.TestCase):
    def test_a_comment_gives_the_file_and_what_it_shows(self):
        self.assertEqual(shots.asked(COMMENT), [(FILE, "the page of a run")])

    def test_a_comment_with_no_file_is_found(self):
        text = "<!-- Screenshot to come: the last lines of make demo. -->"
        self.assertEqual(shots.asked(text), [("", "the last lines of make demo")])

    def test_a_comment_becomes_the_image_with_its_words_and_its_indent(self):
        text = f"1. Open it.\n\n   {COMMENT}\n"
        put = shots.put_page("docs/guides/runs.md", text, {FILE})
        image = "![The page of a run](../images/3.1.2/screenshots/a.png)"
        self.assertEqual(put, f"1. Open it.\n\n   {image}\n")

    def test_a_comment_whose_picture_is_not_there_stays(self):
        self.assertEqual(shots.put_page("docs/a.md", COMMENT, set()), COMMENT)

    def test_a_command_keeps_its_first_letter(self):
        self.assertEqual(shots.alt_text("tumult org check"), "tumult org check")

    def test_a_picture_in_a_comment_is_not_shown(self):
        text = "<!-- Screenshot to come: ![x](b.png) -->![y](images/c.png)"
        self.assertEqual(shots.shown("docs/a.md", text), [("docs/images/c.png", "y")])


class Entries(unittest.TestCase):
    def test_a_good_entry_has_no_fault(self):
        good = page_shot(
            shows=["#x", "[data-testid=run-scope]", 'b:text-is("Approve")']
        )
        self.assertEqual(faults_of(good), [])

    def test_a_selector_that_no_source_has_is_a_fault(self):
        bad = page_shot(shows=["#gone", "[data-testid=gone]", 'b:has-text("Gone")'])
        self.assertEqual(
            faults_of(bad),
            [
                "no page has the id gone",
                "no page has the test id gone",
                "no source has the text 'Gone'",
            ],
        )

    def test_a_text_that_the_page_makes_is_no_fault(self):
        self.assertEqual(faults_of(page_shot(shows=["text=Run 3"], made=["Run 3"])), [])

    def test_a_route_with_no_page_is_a_fault(self):
        self.assertEqual(faults_of(page_shot(route="/slos/an-id")), [])
        self.assertEqual(faults_of(page_shot(route="/tour/", base="labs")), [])
        self.assertEqual(len(faults_of(page_shot(route="/gone"))), 1)
        self.assertEqual(len(faults_of(page_shot(route="/gone/", base="labs"))), 1)

    def test_an_id_that_no_data_step_sets_is_a_fault(self):
        self.assertEqual(faults_of(page_shot(route="/runs/{run.pending}")), [])
        self.assertEqual(
            faults_of(page_shot(route="/runs/{run.gone}")),
            ["no data step sets the id run.gone"],
        )

    def test_an_entry_that_checks_nothing_is_a_fault(self):
        self.assertEqual(len(faults_of(page_shot(shows=[]))), 1)

    def test_a_walk_that_takes_no_such_picture_is_a_fault(self):
        walk = {"group": "dr", "by": "proof"}
        walk["script"] = "scripts/proof/dr-lab/browser.py"
        self.assertEqual(faults_of({**walk, "name": "dr-failover-after"}), [])
        self.assertEqual(len(faults_of({**walk, "name": "slos"})), 1)

    def test_two_entries_with_one_file_and_a_late_after_are_faults(self):
        groups = [{"name": "docs", "stack": "docs"}]
        pair = [page_shot(after="b"), page_shot(name="b"), page_shot(name="b")]
        found = list(shots.order_faults({"groups": groups, "shots": pair}))
        self.assertIn(("b", "two entries have this name"), found)
        self.assertIn(("a", "b is not before it in its group"), found)


class Wanted(unittest.TestCase):
    """What a pass takes, on a list where no file is there."""

    def setUp(self):
        whole = {
            "groups": [{"name": "docs", "stack": "docs"}],
            "shots": [
                page_shot(name="first"),
                page_shot(name="second", after="first", depends=["words"]),
                page_shot(name="third"),
            ],
        }
        for patch in (
            mock.patch.object(shots, "load", return_value=whole),
            mock.patch.object(shots, "state", return_value="to come"),
        ):
            patch.start()
            self.addCleanup(patch.stop)

    def names(self, *named, **env):
        with mock.patch.dict("os.environ", env):
            return [shot["name"] for shot in shots.wanted("docs", list(named))]

    def test_a_pass_takes_what_is_not_right(self):
        self.assertEqual(self.names(), ["first", "second", "third"])

    def test_a_named_picture_brings_the_one_it_comes_after(self):
        self.assertEqual(self.names("second"), ["first", "second"])

    def test_the_pictures_that_wait_for_a_change_can_be_left_or_taken_alone(self):
        skip = self.names(DOCS_SHOTS_WAITING="skip")
        only = self.names(DOCS_SHOTS_WAITING="only")
        self.assertEqual((skip, only), (["first", "third"], ["first", "second"]))


class Private(unittest.TestCase):
    def test_what_no_picture_may_show_is_found(self):
        rules = json.loads((FOLDER / "private.json").read_text(encoding="utf-8"))
        held = ["kro_" + "0" * 24, "a.person@example.com", "/home/someone/tumult"]
        held += ["in /var/tmp/tumult/.env", "/tmp/tumult/.env"]
        for text in held:
            self.assertTrue(any(re.search(r["pattern"], text) for r in rules), text)
        for text in ("kro_••••••••", "Sign in as admin", "docs/home/index"):
            self.assertFalse(any(re.search(r["pattern"], text) for r in rules), text)


class Terminal(unittest.TestCase):
    def run_shot(self, **keys):
        with tempfile.TemporaryDirectory() as folder:
            asked = mock.Mock(work=Path(folder), home=Path(folder), tumult="/bin/true")
            asked.cli_env.return_value = {
                "PATH": "/usr/bin:/bin",
                "TUMULT_DAEMON_URL": "x",
                "TUMULT_DAEMON_TOKEN": "x",
            }
            shot = {"name": "a", "by": "terminal", **keys}
            wrong = cast.terminal(asked, shot)
            page = Path(folder) / "terminal/a.html"
            return wrong, page.read_text(encoding="utf-8")

    def test_the_page_holds_the_command_and_what_it_printed(self):
        wrong, page = self.run_shot(run=["echo '<b>'; echo two"], shows=["two"])
        self.assertIsNone(wrong)
        self.assertIn("&lt;b&gt;\ntwo", page)

    def test_a_command_finds_the_makefile_of_the_repository(self):
        wrong, _ = self.run_shot(run=["make --dry-run lab-reset LAB=chaos"])
        self.assertIsNone(wrong)

    def test_a_command_reads_the_lake_its_entry_names(self):
        wrong, _ = self.run_shot(
            run=['basename "$TUMULT_LAKE_PATH"'],
            lake="topology.duckdb",
            shows=["topology.duckdb"],
        )
        self.assertIsNone(wrong)

    def test_an_output_without_its_text_or_with_another_exit_code_fails(self):
        self.assertIn("does not hold", self.run_shot(run=["echo a"], shows=["b"])[0])
        self.assertIn("ended with 3", self.run_shot(run=["exit 3"])[0])
        self.assertIsNone(self.run_shot(run=["exit 3"], exit=3)[0])

    def test_a_picture_keeps_the_part_of_the_output_between_two_texts(self):
        run = ["printf 'a\\nup\\nuser\\npassword\\nb\\n'"]
        wrong, page = self.run_shot(run=run, between=["up", "password"], shows=["up"])
        self.assertIsNone(wrong)
        self.assertIn(">up\nuser\npassword</pre>", page)

    def test_an_output_without_the_part_fails(self):
        run = ["printf 'up\\nuser\\n'"]
        wrong, _ = self.run_shot(run=run, between=["up", "password"], shows=["up"])
        self.assertIn("does not hold", wrong)


class Walks(unittest.TestCase):
    """What lab.py asks of the picture of a walk, with a stand-in page."""

    @classmethod
    def setUpClass(cls):
        # lab.py runs with a Python that has Playwright; these tests need none.
        api = mock.Mock()
        names = {"playwright": mock.Mock(), "playwright.sync_api": api}
        with mock.patch.dict(sys.modules, names):
            import lab
        cls.lab = lab

    def not_shown(self, box, part=None, whole=False, visible=True):
        def at(place):
            keys = ("x", "y", "width", "height")
            return dict(zip(keys, place, strict=True))

        found = mock.Mock()
        found.is_visible.return_value = visible
        found.bounding_box.return_value = at(box)
        page = mock.Mock(viewport_size={"width": 1440, "height": 1000})
        page.locator.return_value.all.return_value = [found]
        cut = mock.Mock(**{"bounding_box.return_value": at(part)}) if part else None
        return self.lab.not_shown(page, cut, whole, ["#notice"])

    def test_what_is_in_the_window_shows(self):
        self.assertIsNone(self.not_shown((10, 900, 50, 50)))

    def test_what_is_below_or_above_the_window_or_hidden_does_not_show(self):
        self.assertEqual(self.not_shown((10, 1000, 50, 50)), "#notice")
        self.assertEqual(self.not_shown((10, -50, 50, 50)), "#notice")
        self.assertEqual(self.not_shown((10, 10, 50, 50), visible=False), "#notice")

    def test_a_picture_of_the_whole_page_shows_what_is_below_the_window(self):
        self.assertIsNone(self.not_shown((10, 3000, 50, 50), whole=True))

    def test_a_picture_of_a_part_shows_what_is_in_the_part(self):
        self.assertIsNone(self.not_shown((10, 1500, 50, 50), part=(0, 1200, 900, 900)))
        self.assertEqual(
            self.not_shown((1000, 1500, 50, 50), part=(0, 1200, 900, 900)), "#notice"
        )


class Seed(unittest.TestCase):
    def test_the_seed_of_the_demo_runs_with_the_paths_of_this_checkout(self):
        compose = stack.COMPOSE.read_text(encoding="utf-8")
        script = stack.on_this_host(stack.seed_script(compose), "http://127.0.0.1:9")
        self.assertNotIn("$$", script)
        self.assertNotIn("http://tumultd", script)
        # The API has a path of that name too, which stays as it is.
        self.assertIn("/manual/experiments/$VID/submit", script)
        self.assertNotIn(f"/manual{stack.DEMO}", script)
        self.assertIn(f" {stack.DEMO}/experiments/*.toon", script)
        for name in re.findall(r"^\s*sh (\S+)", script, re.M):
            self.assertTrue(Path(name).is_file(), name)


class LostDocker(unittest.TestCase):
    def test_docker_goes_while_the_database_is_paused_and_both_come_back(self):
        calls = []

        def docker(*args):
            calls.append(args)
            said = "healthy" if "Health" in str(args) else "true"
            return mock.Mock(returncode=0, stdout=f"{said}\n")

        stop = ("stop", "--time", "1", demo.PROXY)
        with mock.patch.object(demo, "docker", docker):
            with demo.LostDocker() as _:
                for _ in range(100):
                    if stop in calls:
                        break
                    time.sleep(0.01)
        self.assertEqual(calls[1], stop)
        self.assertEqual(
            calls[2:4], [("unpause", demo.DATABASE), ("start", demo.PROXY)]
        )


class ThisRepository(unittest.TestCase):
    def test_the_list_of_the_pictures_has_no_fault(self):
        self.assertEqual(shots.faults(), [])


if __name__ == "__main__":
    unittest.main()
