# Tumult lab kit

The parts every learning lab shares. The chaos lab runs on it, and the DR,
performance and resilience labs build on it.

| Module | What it holds |
|---|---|
| `labkit.access` | The local access guard and the open health check |
| `labkit.sessions` | One memory-only session per browser and lab |
| `labkit.runs` | The run lifecycle on disk, Tumult in its own process group, and the run slot |
| `labkit.kronika` | In the demo stack: each run goes to Krönika, and the lab checks that it arrived |
| `labkit.run_api` | The status, lesson and run routes |
| `labkit.manifest` | The lesson manifest, read and checked at start |
| `labkit.journal` | Lesson checks judged on the facts of the run journal |
| `labkit.journal_reader` | The journal reader that `scripts/check-proof-journals.py` also uses |
| `labkit.tutor` | The tutor hook; each lab brings its prompt and context |
| `labkit.shell` | The web shell assets at `/kit`, and the one app that hosts every lab |
| `labkit.table` | The lab table of the demo stack (`labs/labs.json`), with the standard library alone |
| `labkit.reset` | The soft reset of a lab: the Reset button of its page calls the targets of the lab |
| `labkit.testing` | Test helpers for a lab's compose file |

## The labs shell

The demo stack runs every lab in one app on <http://localhost:8088/>.
`create_shell` makes it: the home page at `/` lists the labs, and each lab
answers under its own path, such as `/chaos/`.

```python
from labkit.shell import Lab, create_shell

shell = create_shell(
    [Lab("chaos", "Chaos lab", "Turn on one fault and watch what changes.", make_chaos_app)]
)
```

The home page has three parts: the lab with `start=True`, such as the
Tour of the labs image, as the one first step of a new learner; the other
labs; and Krönika, at the `kronika_url` that `create_shell` takes.

`make_chaos_app(slot)` builds the app of the lab with the `RunSlot` of the
shell. Every lab gets the same slot, so one experiment runs at a time
across the shell. While the chaos lab runs, another lab answers a start
with 409 and `The chaos lab is running an experiment. Wait until it ends,
or stop it there.` A lab alone has a slot of its own.

A lab page names its assets and its API relative to the page:
`kit/shell.css`, `./kit/shell.js` and `api/...`, never `/kit` or `/api`.
Then the same page works alone at `/` and in the shell at `/chaos/`. The
session cookie of a lab has the path of the lab, so two labs never share
a session. A path without its last slash, such as `/chaos`, moves to
`/chaos/`.

## The lab table and the reset of a lab

`labs/labs.json` has one row for each lab of the demo stack. Make, the
labs shell and `make lab-check` read it with `load_table`:

```json
{
  "id": "chaos",
  "path": "chaos",
  "kind": "kit",
  "environment": "lab",
  "services": ["chaos-setup", "chaos-target"],
  "volumes": [],
  "reset": [
    { "service": "chaos-target", "base": "LAB_TARGET_URL", "path": "/reset", "auth": "control" }
  ],
  "check": [{ "lesson": "latency" }]
}
```

- `make lab-reset LAB=chaos` removes the `services` and the `volumes` of the
  lab and starts the services again. Krönika keeps every run.
- The shell serves the lab at `path`, and `<path>/api/reset` makes the
  `reset` calls in order: `POST` to `path` under the address of the setting
  `base` of the shell, with the control token when `auth` is `control`. No
  reset runs while a lab runs an experiment. A lab with no call names the
  hard reset instead.
- `make lab-check` runs the `check` lessons of each lab and finds each run
  in Krönika in the `environment` of the lab. A lesson of the tour (`kind`
  `tour`) also names its `experiment`.

A test fails when the table and the compose files disagree: a service of
the labs file with no lab, a volume that another service also mounts, or a
reset call to a target that is not a service of the lab.

A lab page shows Reset with `setUpReset()` of `./kit/reset.js`. The page
holds `#reset-panel`, `#reset-help`, the button `#lab-reset` and the line
`#reset-status`. A lab alone has no reset, so the part stays hidden.

## Lesson manifest

A lab lists its lessons as data in one JSON file. The lab reads the file at
start with `load_manifest`. A broken manifest stops the lab, and the error
names each broken field:

```text
Lesson manifest /app/agent/lessons.json is broken:
- lessons[0].order: Input should be greater than or equal to 1
- lessons[1].checks[0].value: "complete" is not one of completed, deviated, aborted, failed, interrupted, halted
```

An example with one lesson:

```json
{
  "format": "tumult-lab-lessons/v1",
  "lessons": [
    {
      "id": "load-step",
      "order": 1,
      "title": "A step in load",
      "description": "Raise the request rate in one step.",
      "teaches": "Latency grows before errors do.",
      "experiment": "experiments/step.toon",
      "parameters": { "rate_rps": { "min": 1, "max": 50, "default": 10 } },
      "phases": [
        { "id": "baseline", "title": "Baseline" },
        { "id": "load", "title": "Under load" }
      ],
      "checks": [
        { "fact": "status", "op": "in", "value": ["completed", "deviated"] },
        { "fact": "rollbacks", "op": "at_least", "value": 1 }
      ]
    }
  ]
}
```

### Fields

| Field | What it holds |
|---|---|
| `format` | Always `tumult-lab-lessons/v1` |
| `lessons` | One or more lessons |
| `id` | The lesson name in URLs and run records: lower case letters, digits and `-`. No two lessons share one. |
| `order` | The place in the lesson list, from 1. No two lessons share one. The list follows `order`, not the place in the file. |
| `title` | The name the learner sees |
| `description` | What the lesson does, in one line |
| `teaches` | What the learner takes away |
| `experiment` | The experiment file, relative to the manifest. It must be inside the folder of the manifest, set `target.environment: lab`, and have a title that starts with `lab `. |
| `parameters` | Optional. The values a learner may set, each with a `min`, a `max` and a `default`. The default lies in the range. |
| `phases` | The steps of a run, in order, each with an `id` and a `title`. No two steps share an id. |
| `checks` | Tests of the run journal, each with a `fact`, an `op` and a `value` |

Any other field is refused, unless the lab adds it (see below).

### Checks

A check compares one fact of the run journal with a value. The lab reads
the facts with the reader of `scripts/check-proof-journals.py`, so they have
the same names and values there (see [Journal checks](#journal-checks)).

| Fact | Value | Ops |
|---|---|---|
| `status` | completed, deviated, aborted, failed, interrupted or halted | `equals`, `in` |
| `hypothesis_before`, `hypothesis_after` | true or false | `equals` |
| `rollbacks`, `rollback_failures` | A whole number, 0 or more | `equals`, `at_least`, `at_most` |
| `load_result` | true or false: the journal has a load result | `equals` |
| `rpo_measured_s` | A number of seconds | `equals`, `at_least`, `at_most` |
| `objectives.<id>` | The state of one objective: met, breached or inconclusive | `equals`, `in` |

`in` takes a list of values. A fact that the journal does not have fails its
check.

### Use it in a lab

```python
from labkit.journal import check_results, journal_facts
from labkit.manifest import Lesson, Manifest, load_manifest


class ChaosLesson(Lesson):
    fault: Literal["latency", "http-errors"]


manifest = load_manifest(Path("lessons.json"), Manifest[ChaosLesson])
lesson = manifest.lesson("latency")  # a ValueError for an unknown id
values = lesson.parameter_values({"rate_rps": 20})  # a ValueError outside a range
# After a run: a JournalError when the run has no journal the lab can read.
facts = journal_facts(engine.journal_path(run_id))
checks = check_results(lesson, facts)  # each check, the journal value, pass or fail
```

A lab adds fields of its own by subclassing `Lesson`. The chaos lab adds
`fault`, checks that each lesson has the three phases it measures, and keeps
its lessons in `chaos-lab/agent/lessons.json`.

### Schema

`lesson-manifest.schema.json` is the JSON Schema of the format, for editors
and review. A test makes it from the models of `labkit.manifest`. When they
change, write it again from `labs/kit` with
`TUMULT_BLESS=1 python -m pytest tests/test_manifest.py`, never by hand.

The loader also checks what the schema cannot: ids, orders and phase ids are
unique, each experiment file is a file inside the folder of the manifest,
each default lies in its range, and each check fits the fact it names.

It also reads each experiment file. A lab experiment runs in the
environment `lab` and its title starts with `lab `, so in Krönika its runs
are in the environment `lab` and the score tree puts them under the team
`learners`. A file that does not is refused:

```text
- lessons[0].experiment: the experiment experiments/step.toon must set target.environment to lab, not none, so its runs are in the lab environment of Krönika
```

## Runs in Krönika

In the demo stack each lab run goes to Krönika, the web UI of Tumult. The
compose file gives the lab these settings, and `Kronika.from_env()` reads
them:

| Setting | What it is |
|---|---|
| `LAB_DAEMON_URL` | The daemon, as the lab reaches it: `http://tumultd:4318` |
| `LAB_DAEMON_TOKEN_FILE` | The file with the token of the user `lab-runner`, which the service `lab-setup` writes |
| `LAB_KRONIKA_URL` | Krönika, as the browser reaches it, for the link to the run |
| `LAB_OTLP_ENDPOINT` | The collector, for the traces of the run |

The settings are the lab's own: a `TUMULT_DAEMON_URL` in the shell of a
developer sends no lab run. The run of `tumult run` gets
`TUMULT_DAEMON_URL`, `TUMULT_DAEMON_TOKEN` and
`OTEL_EXPORTER_OTLP_ENDPOINT` from them, and sends the journal of the run
itself. Pass the lab `kronika=Kronika.from_env()`, and in the run:

```python
sent = self._sending()  # the arguments and the environment of `tumult run`
process = await self._run_tumult(
    ["run", experiment, "--journal-path", journal, *sent.arguments],
    cwd=folder,
    env={"PATH": os.defpath, **sent.environment},
    timeout_s=45,
)
# Once Tumult ended: ask Krönika for the run.
await self._record_arrival(record, sent)
```

The run record then has `kronika`: `{"saved": true, "url": ...}` with the
link to the run in Krönika, or `{"saved": false, "reason": ...}` with why
it is not there, such as what `tumult run` said when the daemon refused the
journal. A lab with no `LAB_DAEMON_URL`, such as the standalone chaos lab,
runs with `--no-ingest` and records nothing.

A run that another tool sent, such as a run of the Tour through tumult-mcp,
is looked up by its id: `look_up(kronika, run_id, missing)` gives the same
answer, with `missing` as the reason when Krönika has no such run.

## Journal checks

A lesson is judged on the journal of its run, not on files the lab writes
itself. A lab runs `tumult run <experiment> --journal-path <run folder>/journal.toon`,
so `RunLifecycle.journal_path(run_id)` finds the journal. Tumult writes every
journal as TOON.

`journal_facts` reads the journal with `labkit.journal_reader`, the reader of
`scripts/check-proof-journals.py`. It gives these facts:

| Fact | Where the journal holds it |
|---|---|
| `status` | `status` |
| `hypothesis_before` | `steady_state_before.met` |
| `hypothesis_after` | `steady_state_after.met` |
| `rollbacks` | The number of `rollback_results` |
| `rollback_failures` | `rollback_failures` |
| `load_result` | True when the journal has a `load_result` |
| `rpo_measured_s` | `objectives.rpo_measured_s` |
| `objectives.<id>` | The `state` of objective `<id>` in `objectives.verdicts` |

A fact the journal does not hold is `null`, and its check fails.

`check_results` gives each check of the lesson, in manifest order, with the
value of the journal and whether the check passed. This is what a learner
sees for each check:

```json
{ "fact": "rollback_failures", "op": "equals", "value": 0, "seen": 1, "passed": false }
```

The chaos lab keeps this list in the `checks` field of the run record. Its
run panel lists each check with pass or fail, the rule and the value of the
journal. A failed check fails the run.

A run with no journal, or with a journal that cannot be read or has no
`status`, raises `JournalError`. Then no check passes: the lab fails the run
and shows the reason.

`labkit.journal_reader` uses the standard library only, so the script loads
it without the packages of the kit. A change to it also runs the Examples
proof workflow.
