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
| `labkit.progress` | The progress of each lesson, and what a locked lesson needs first |
| `labkit.lesson_api` | The routes of the lessons with their progress, and the answers to a lesson with no run |
| `labkit.hooks` | The calls to the control API of a lab target before and after a run |
| `labkit.journal` | Lesson checks judged on the facts of the run journal |
| `labkit.slo` | Each run checked against the SLO of the lab target with `tumult slo check`, as facts and words |
| `labkit.estimate` | The prediction of the learner, saved as the estimate block of the run and judged by its journal |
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
across the shell. While the chaos lab runs, a start in any lab, the chaos
lab too, answers 409 with the lab and its lesson: `The chaos lab is running
the lesson Slow responses. Wait until it ends, or stop it there.` A lab
whose page has no Stop, such as the Tour, takes the slot with
`stoppable=False`, and the answer ends at `Wait until it ends.` A lab alone
has a slot of its own.

A lab page names its assets and its API relative to the page:
`kit/shell.css`, `./kit/shell.js` and `api/...`, never `/kit` or `/api`.
Then the same page works alone at `/` and in the shell at `/chaos/`. The
session cookie of a lab has the path of the lab, so two labs never share
a session. A path without its last slash, such as `/chaos`, moves to
`/chaos/`.

Two helpers of `kit/shell.js` keep the journey of a learner in one line.
`inLabsShell()` says whether the page runs in the labs shell, so a lab
that also runs alone shows its **All labs** link in the shell only.
`withLabLink(url)` adds the address of the page to the link of a run in
Krönika, as `?lab=`, and the page of the run in Krönika then shows **Back
to the lab**. Krönika takes a loopback address only.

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
  `base` of the shell, with the control token when `auth` is `control`. A
  call sends its `body` as JSON (`{}` by default) and waits `timeout_s` for
  the answer (5 seconds by default, 300 at most). No reset runs while a lab
  runs an experiment. A lab with no call names the hard reset instead.
- `make lab-check` runs the `check` lessons of each lab in order, waits for
  each run to end, and finds each run in Krönika in the `environment` of
  the lab. A lesson of the tour (`kind` `tour`) also names its
  `experiment`.
- The `kind` says how the lab starts a run. A `kit` lab, such as the chaos
  lab, starts it on `api/runs`. A `predict` lab, such as the performance
  lab, starts it on `api/lessons/<id>/runs` with a prediction, as a
  learner does. Each of its lessons names its `choice`: the place of the
  answer to the question of the lesson, from 0.
- A lab that combines the targets of other labs, such as the resilience
  lab, may own no service. It names those labs in `uses`, such as
  `["perf", "dr"]`. Its reset calls go to their services, and
  `make lab-reset LAB=resilience` starts their services and volumes again.

`make lab-check` runs the seven lessons of the performance lab that run, each with
the right answer of its question (`predict.answer` in
`perf-lab/perflab/lessons.json`):

| Lesson | `choice` | The answer |
|---|---|---|
| `baseline` | 1 | About 200 |
| `tail` | 2 | p99 |
| `soak` | 1 | p95 grows at most 10 % from the first windows to the last |
| `saturation` | 1 | About 400 checkouts a second, each about 4 times slower |
| `fault` | 1 | Checkouts take about twice as long, and none fails |
| `regression` | 1 | Regressed: its p95 is about 30 % higher |
| `slo` | 1 | It misses the SLO: the users past the queue get 503 at once, so many checkouts fail |

A lesson opens once the one before it is done, so the order counts. When
one lesson fails, the lab refuses the next ones, and lab-check says so for
each. A test fails when a `choice` of the table is not the answer of its
lesson.

A lesson with no run, such as `art9`, the last lesson of the performance
lab, is not in the table: lab-check checks each lesson by its run in
Krönika, and that lesson makes none. The live proof of its lab checks
what it reads.

A test fails when the table and the compose files disagree: a service of
the labs file with no lab, a volume that another service also mounts, or a
reset call to a target that is not a service of the lab.

A lab page shows Reset with `setUpReset()` of `./kit/reset.js`. The page
holds `#reset-panel`, `#reset-help`, the button `#lab-reset` and the line
`#reset-status`. A lab alone has no reset, so the part stays hidden.

A lab page shows how to sign in to Krönika with `setUpSignIn()` of
`./kit/sign-in.js`. It fills each place with `data-sign-in="admin"`, or
`data-sign-in="learner admin"` for a choice, and shows it. The password of a
new demo is there. For any other password the page names `DEMO_PASSWORD` of
`.env`. A lab alone has no Krönika, so a hidden place stays hidden. Write no
password in a lab page or a lesson.

## Lesson manifest

A lab lists its lessons as data in one JSON file. The lab reads the file at
start with `load_manifest`. A broken manifest stops the lab, and the error
names each broken field:

```text
Lesson manifest /app/agent/lessons.json is broken:
- lessons[0].order: Input should be greater than or equal to 1
- lessons[1].checks[0].value: "complete" is not one of completed, deviated, aborted, failed, interrupted, halted
```

An example with two lessons. The first runs an experiment. The second runs
nothing: the learner reads and answers, and it opens once the first is done.

```json
{
  "format": "tumult-lab-lessons/v2",
  "lab": "perf",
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
      ],
      "before": [
        { "target": "shop", "call": "/admin/build", "body": { "build": "1.1.0" } }
      ],
      "after": [{ "target": "shop", "call": "/admin/reset" }],
      "timeout_s": 240
    },
    {
      "id": "read-the-tail",
      "order": 2,
      "kind": "read",
      "title": "Read the tail",
      "description": "Find the slow requests of your run in Krönika.",
      "teaches": "A mean hides the slow tail; p99 shows it.",
      "requires": ["load-step"],
      "reading": [
        {
          "title": "Performance",
          "summary": "The latency of each run of the shop.",
          "kronika": "/performance"
        }
      ],
      "questions": [
        {
          "id": "tail",
          "prompt": "Which number shows the slowest requests?",
          "choices": ["The mean", "p99"],
          "answer": "p99",
          "explain": "p99 is the time 99 of 100 requests stay under."
        }
      ]
    }
  ]
}
```

### Fields

| Field | What it holds |
|---|---|
| `format` | Always `tumult-lab-lessons/v2` |
| `lab` | The id of the lab, such as `chaos`: lower case letters, digits and `-`. It is the path of the lab in the labs shell, and the lessons and their progress belong to it. |
| `lessons` | One or more lessons |
| `id` | The lesson name in URLs and run records: lower case letters, digits and `-`. No two lessons share one. |
| `order` | The place in the lesson list, from 1. No two lessons share one. The list follows `order`, not the place in the file. |
| `title` | The name the learner sees |
| `description` | What the lesson does, in one line |
| `teaches` | What the learner takes away |
| `kind` | Optional. `run` (the default): the lesson runs an experiment. `read`: the lesson runs nothing (see [Lessons with no run](#lessons-with-no-run)). |
| `requires` | Optional. The ids of the lessons to finish first. Each comes before this lesson in the order (see [Prerequisites and progress](#prerequisites-and-progress)). |

A run lesson also has these fields:

| Field | What it holds |
|---|---|
| `experiment` | The experiment file, relative to the manifest. It must be inside the folder of the manifest, set `target.environment: lab`, and have a title that starts with `lab `. It may be a GameDay file instead: its title starts with `lab `, and it names one experiment or more, each a lab experiment in the same folder (see [GameDay journals](#gameday-journals)). |
| `parameters` | Optional. The values a learner may set, each with a `min`, a `max` and a `default`. The default lies in the range. |
| `phases` | The steps of a run, in order, each with an `id` and a `title`. No two steps share an id. |
| `checks` | Tests of the run journal, each with a `fact`, an `op` and a `value` |
| `before`, `after` | Optional. Calls to the control API of a lab target before and after the run (see [Hooks](#hooks)). |
| `timeout_s` | Optional. How many seconds the run may take, from 1 to 3600; 45 when it is not set (see [Time limit](#time-limit)). |

A read lesson has `reading` and `questions` in their place. A lesson of one
kind with a field of the other kind is refused. Any other field is refused,
unless the lab adds it (see below).

A manifest of the first format, `tumult-lab-lessons/v1`, has no lab id. The
lab refuses it and says what to change:

```text
- format: tumult-lab-lessons/v1 is the format before lab ids: set format to tumult-lab-lessons/v2 and add lab, the id of the lab, such as chaos
```

### Prerequisites and progress

A lesson lists in `requires` the lessons to finish first. It is locked until
they are done. A locked lesson says what to finish first, in the same words
on its card and in the answer of the lab:

```text
Finish the lessons "Back up, then prove it" and "Planned switchover" first.
```

A lab does not start the run of a locked lesson (409, with that sentence)
and takes no answers to it.

`LessonBook` (labkit.progress) gives the state of each lesson:

| State | When |
|---|---|
| `done` | A run lesson: one of its runs completed, so it passed the checks of its lesson. A read lesson: each question was answered right once. |
| `tried` | A run lesson with runs, none of them completed |
| `new` | Nothing yet |
| `locked` | A lesson it requires is not done |

The progress belongs to the lab, not to a browser. It comes from the run
records of the lab and from `answers.json` in its data folder, so it outlasts
a reload and a restart.

### Lessons with no run

A lesson with `kind: read` runs nothing. The learner reads, then answers its
questions, such as "Read it like an auditor" of the DR lab. It has these
fields in place of the fields of a run lesson:

| Field | What it holds |
|---|---|
| `reading` | Optional. What to read, each with a `title`, a `summary` and, for a page of Krönika, its path in `kronika`, such as `/dr`. In the demo stack the page links to that page of Krönika. |
| `questions` | One or more questions, each with an `id`, a `prompt`, two to six `choices`, the right `answer` (one of the choices, as it reads) and `explain`, why it is right. No two questions share an id. |

The lab checks the answers. A right answer shows its `explain`; a wrong one
asks the learner to look again. The lesson is done once each answer is
right, and stays done.

### Hooks

A run lesson may call the control API of a lab target before its run
(`before`) and after it (`after`), such as a switch of the build of the shop
or a new standby for the DR pair. Each hook has these fields:

| Field | What it holds |
|---|---|
| `target` | A target the lab names, such as `shop` |
| `call` | The path of the call on the target, such as `/admin/build` |
| `body` | Optional. The JSON object the call sends; `{}` when it is not set |
| `timeout_s` | Optional. How many seconds the call may take, from 1 to 600; 30 when it is not set |

A hook is a POST of `body` to `call`, with the control token of the lab in
`Authorization: Bearer <token>`, as the control APIs of the lab targets take
it. A target that answers anything but 2xx, or does not answer, fails the
hook.

The lab names its targets when it reads the manifest, and gives the address
and token of each to its run lifecycle. A hook to another target is refused
at start:

```python
from labkit.hooks import Target

shop = {"shop": Target("http://perf-target:8080", control_token())}
manifest = load_manifest(Path("lessons.json"), targets=shop)
engine = MyLab(data_dir, "tumult", targets=shop)
```

In a run, call the `before` hooks before Tumult starts, and the `after` hooks
once Tumult ended, also after a failure, a stop or the time limit, so each
target ends as the lesson left it. `_call_hooks` keeps each answer as an
event of the run, and raises `HookError` at the first hook that fails:

```python
try:
    await self._call_hooks(record, lesson.before, "before")
    process = await self._run_tumult(arguments, cwd=folder, env=env, timeout_s=lesson.timeout_s)
    outcome = "completed" if process.returncode == 0 else "failed"
except (HookError, TimeoutError) as error:
    await self._terminate()
    record["explanation"] = str(error)
finally:
    try:
        await self._call_hooks(record, lesson.after, "after")
    except HookError as error:
        outcome = "failed"
        record["explanation"] = str(error)
    self._finish(record, outcome)
```

A failed `before` hook stops the run before Tumult starts, and the hooks
after it in the list do not run. The `after` hooks still run. `LessonLab`
in `tests/conftest.py` is a whole lab that runs its lessons this way.

### Steps that call a target

A step of an experiment calls a target with `tumult-http` `send`, and the
control token as a secret of type env:

```toon
secrets:
  lab:
    control_token:
      type: env
      key: LAB_CONTROL_TOKEN
method[1]:
  - name: lose-6-of-8-workers
    activity_type: action
    provider:
      type: native
      plugin: tumult-http
      function: send
      arguments:
        url: "${shop}/admin/fault"
        headers:
          authorization: "Bearer ${secrets.lab.control_token}"
        json:
          fault: workers
          lose: 6
          duration_s: 20
        timeout_s: 3
```

A request that carries a secret goes only to a host the tool policy lists.
`_run_tumult` sees to it for `tumult run` and `tumult gameday run`: while
the system has no tool policy (`/etc/tumult/tools.toon`), it writes
`.tumult/tools.toon` in the HOME of the run with
`tumult tools allow-host <host:port> --policy <file>` for each target, and
the run does not start when Tumult does not write it (`PolicyNotWritten`,
an `OSError`). Give the run a HOME of its own, such as its folder. The labs
image has a system policy that lists the targets of the stack
(`docker/policies/labs.toon`), so the lab writes nothing there.

### Time limit

A run lesson has a time limit, `timeout_s`, of 45 seconds unless it sets
another, up to 3600 for a long DR or soak run. Pass it to `_run_tumult`. A
run that goes on longer stops, and its explanation says why:

```text
The run took longer than the 45 s its lesson allows, so the lab stopped Tumult.
```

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
| `load.throughput_rps`, `load.latency_p50_ms`, `load.latency_p95_ms`, `load.latency_p99_ms`, `load.error_rate` | A number, 0 or more: requests a second, milliseconds, or the share of failed requests from 0 to 1 | `equals`, `at_least`, `at_most` |
| `load.total_requests` | A whole number, 0 or more | `equals`, `at_least`, `at_most` |
| `rto_measured_s`, `rpo_measured_s` | A number of seconds | `equals`, `at_least`, `at_most` |
| `objectives.<id>` | The state of one objective: met, breached or inconclusive | `equals`, `in` |
| `step.<name>` | The text a step of the method printed, such as `lab-pg-standby:5432` | `equals`, `in` |
| `step.<name>.body.<key>` | A value of the JSON body a `tumult-http` step got, with a `.<key>` for each object it is in, such as `step.how-the-shop-paid.body.payment.fallbacks` | `equals`, `in`, `at_least`, `at_most` |
| `windows.during_outage`, `windows.with_errors_during_outage` | A whole number, 0 or more: the windows of the load that overlap the outage, and those of them with errors | `equals`, `at_least`, `at_most` |
| `windows.cover_outage` | true or false: the windows of the load span the whole outage | `equals` |
| `slo.<SLO id>.budget_burned`, `slo.<SLO id>.downtime_seen_s` | A number, 0 or more: the share of the error budget of one window the run spent, and the downtime its events saw in seconds | `equals`, `at_least`, `at_most` |
| `slo.<SLO id>.bad_events`, `slo.<SLO id>.valid_events` | A whole number, 0 or more | `equals`, `at_least`, `at_most` |
| `slo.<SLO id>.rts_met` | true or false: the outage, handled as fast as in the run, meets the duration and downtime criterion of RTS 2024/1772 | `equals` |
| `slo_check.result` | What `tumult slo check` said of the run against the SLO file of the lab target: met, missed or nothing_to_judge (see [The SLO of the lab target](#the-slo-of-the-lab-target)) | `equals`, `in` |
| `slo_check.attainment` | A number from 0 to 1: the share of the samples the check read that were good | `equals`, `at_least`, `at_most` |
| `slo_check.good_events`, `slo_check.valid_events` | A whole number, 0 or more: the good samples, and the samples the check read | `equals`, `at_least`, `at_most` |
| `gameday.score`, `gameday.pass_rate`, `gameday.recovery`, `gameday.load_impact`, `gameday.compliance` | A number, 0 or more: the score of a GameDay and its parts | `equals`, `at_least`, `at_most` |
| `gameday.runs` | A whole number, 0 or more: the runs of a GameDay | `equals`, `at_least`, `at_most` |
| `gameday.stopped`, `gameday.passed` | true or false: the GameDay stopped before its last experiment; it ran every experiment and scored 0.90 or more | `equals` |
| `exit_code` | A whole number, 0 or more: the exit code of the Tumult command, which the lab adds to the facts | `equals`, `at_least`, `at_most` |
| `run.<n>.<fact>` | A fact of run `<n>` of a GameDay, from 1, such as `run.2.objectives.rto` | the ops of that fact |

A check of a `step.<name>.body.<key>` may
name a `missing` value: the fact reads as that value when the object the
key is in is there and leaves the key out, such as `"missing": 0` for a
count. When that object is not there, the check fails.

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

A lab with prerequisites, progress or lessons with no run keeps a
`LessonBook` and adds the lesson routes:

```python
from labkit.lesson_api import add_lesson_routes
from labkit.progress import LessonBook

self.book = LessonBook(manifest, data_dir)  # in the lab engine
# In start(): LessonLocked, with what to finish first, for a locked lesson.
lesson = self.book.open_lesson(lesson_id, await self.list_runs())
add_lesson_routes(app)  # GET api/lessons, POST api/lessons/<id>/answers
```

`GET api/lessons` gives the lab id and each lesson with its `state` and the
`locked` sentence, without the answers of its questions. `POST
api/lessons/<id>/answers` takes `{"answers": {"<question id>": <place of the
choice, from 0>}}` and gives each question `right` and `explain`, and the
lesson `done`.

The page of the lab draws them with `kit/shell.js`:

```js
import { renderLessons, renderReadLesson } from "./kit/shell.js";

renderLessons($("lessons"), lessons, { selected, onSelect });
renderReadLesson($("lesson"), lesson, { onAnswered });
```

`renderLessons` draws a card per lesson with its state (Done, Tried, Not
started or Locked), "Read and answer. Nothing runs." for a lesson with no
run, and the sentence of what to finish first for a locked lesson.
`renderReadLesson` draws what to read, with a link to each page of Krönika,
and the questions with a "Check my answers" button. A locked lesson shows its
questions with the button off and what to finish first.

### Schema

`lesson-manifest.schema.json` is the JSON Schema of the format, for editors
and review. A test makes it from the models of `labkit.manifest`. When they
change, write it again from `labs/kit` with
`TUMULT_BLESS=1 python -m pytest tests/test_manifest.py`, never by hand.

The loader also checks what the schema cannot: ids, orders, phase ids and
question ids are unique, each experiment file is a file inside the folder of
the manifest, each default lies in its range, each check fits the fact it
names, each prerequisite is an earlier lesson, each answer is one of its
choices, and each hook calls a target the lab names.

It also reads each experiment file. A lab experiment runs in the
environment `lab` and its title starts with `lab `, so in Krönika its runs
are in the environment `lab` and the score tree puts them under the team
`learners`. A file that does not is refused:

```text
- lessons[0].experiment: the experiment experiments/step.toon must set target.environment to lab, not none, so its runs are in the lab environment of Krönika
```

## Predictions

Before a run the learner says what will happen. The start of a run takes
it as `estimate`, in the words of Tumult:

```json
{ "scenario_id": "latency", "armed": true, "estimate": { "expected_outcome": "deviated" } }
```

`expected_outcome` is `deviated`, `recovered` or `unaffected`. Any other
value or field is refused with 422, and no run starts. `estimate` is
optional; a run without it has no estimate.

The run routes pass it to the lab as `start(scenario_id, estimate)`. The
lab passes it on to `_begin(..., estimate=estimate)` and writes it into the
experiment of the run with `estimate_block`:

```python
from labkit.estimate import Estimate, estimate_block

async def start(self, scenario_id: str, estimate: Estimate | None = None) -> dict:
    lesson = self.book.open_lesson(scenario_id, await self.list_runs())
    return await self._begin(
        lesson.id, lesson.title, {}, "Starting a lesson run.",
        lambda record: self._run_lesson(record, lesson, estimate),
        estimate=estimate,
    )

# In the run: the experiment text, then its estimate block.
text = experiment + (estimate_block(estimate) if estimate else "")
```

Tumult keeps the estimate in the journal and judges it against what the run
measured: `analysis.estimate_accuracy` is 1 when the run measured the
expected outcome, and 0 when it measured another. A run that deviated
measured `deviated`. The run record keeps it in `estimate`:

| When | `estimate` |
|---|---|
| No prediction | `null` |
| The run goes on | `{"expected_outcome": "deviated", "accuracy": null}` |
| Tumult judged it | `{"expected_outcome": "deviated", "accuracy": 1.0}` |
| The run stopped, or its method failed | `accuracy` stays `null` |

`_finish` reads the judgement from the journal with `journal_estimate`. A
journal that cannot be read leaves the prediction not judged, and the lab
logs why.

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
    timeout_s=lesson.timeout_s,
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
| `load.throughput_rps`, `load.latency_p50_ms`, `load.latency_p95_ms`, `load.latency_p99_ms`, `load.error_rate`, `load.total_requests` | The field of the same name in `load_result` |
| `rto_measured_s` | `objectives.rto_measured_s`, none when the run saw no outage or did not recover |
| `rpo_measured_s` | `objectives.rpo_measured_s` |
| `objectives.<id>` | The `state` of objective `<id>` in `objectives.verdicts` |
| `step.<name>` | The `output` of step `<name>` in `method_results`, none when it printed nothing |
| `step.<name>.body.<key>` | The value at that key of `body` in the `output` of a `tumult-http` step, when `body` is a JSON object; none for a list |
| `windows.<fact>` | The `samples` of `load_result` against `outage_started_at_ns` and `recovered_at_ns` of `post_result`; none when the run had no windows, saw no outage or did not recover |
| `slo.<SLO id>.<fact>` | The entry of `slo_impacts` for that SLO; `rts_met` is `rts.criterion_met`, none when the run cannot tell |

The `windows.` and `slo.` facts come from the kit, not from the reader of
`scripts/check-proof-journals.py`. The `slo_check.` facts come from
`tumult slo check`, not from the journal: see
[The SLO of the lab target](#the-slo-of-the-lab-target).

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

### The SLO of the lab target

A lab with a target keeps one SLO file for it, and gives it to its
`RunLifecycle` as `slo`. Once Tumult ended, the lab calls
`await self._check_slo(record)` before it judges the lesson. The kit runs

```sh
tumult slo check <SLO file> --journal <run folder>/journal.toon
```

with a time limit of 30 s, and keeps the result on the record as
`slo_check`: the SLO, the result (`met`, `missed` or `nothing_to_judge`),
the good and valid samples, the target, the command, the lines it printed
and the result in words. The check opens no lake and needs no daemon, so a
lab alone runs it too. A check that does not run gives no result and says
why; it never fails the run. A run with no journal is not checked. The lab
adds `check_facts(record["slo_check"])` to the facts of the journal, so a
lesson may check `slo_check.result`. The page of the lab draws the line with
`renderSloCheck` of `kit/shell.js`.

| Lab | SLO file | Probe of each event |
|---|---|---|
| Chaos lab | `chaos-lab/agent/slos/teaching-api.slo.yaml` | `steady` |
| Performance lab and resilience lab | `perf-lab/perflab/slos/checkout.slo.yaml` | `checkout`; only the SLO lesson of the performance lab has it |
| DR lab | `dr-lab/drlab/slos/orders.slo.yaml` | `orders-app` |

The tests answer the check with what the real command printed on the
recorded journals of each lab (`<lesson>.slo-check.txt` next to them).
`python3 scripts/proof/slo-check/check.py <tumult>` runs the real command on
each again, and `--bless` writes what it prints now.

### GameDay journals

A lesson whose `experiment` is a GameDay file runs `tumult gameday run`,
which writes one journal for the day, with the journal of each run in it.
`journal_facts` reads such a journal (it has a `gameday_id`) as the facts of
the day and of each run:

| Fact | Where the journal holds it |
|---|---|
| `gameday.score` | `resilience_score.overall` |
| `gameday.pass_rate`, `gameday.recovery`, `gameday.load_impact`, `gameday.compliance` | `pass_rate`, `recovery_compliance`, `load_impact_tolerance` and `compliance_coverage` of `resilience_score`; none for a part that was not measured |
| `gameday.runs` | The number of `experiment_journals` |
| `gameday.stopped` | True when the journal has `stopped` |
| `gameday.passed` | True when it did not stop and its score is 0.90 or more: when `tumult gameday run` exits 0 |
| `load_result`, `load.<number>` | The shared load of the day, as for one run |
| `run.<n>.<fact>` | Each fact of one run above, of the run at place `<n>` of `experiment_journals`, from 1 |

`gameday_files` gives the experiment files of a GameDay file, so a lab can
fill in the values of each run. In the demo stack `arrival` asks Krönika for
each run of the day and for the GameDay itself (`GET /api/runs/<gameday_id>`,
the campaign): it is saved when Krönika holds them all. The answer keeps
each run in `runs`, and the link to the GameDay with the state and the
environment of its campaign in `gameday`.
