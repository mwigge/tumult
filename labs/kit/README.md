# Tumult lab kit

The parts every learning lab shares. The chaos lab runs on it, and the DR,
performance and resilience labs build on it.

| Module | What it holds |
|---|---|
| `labkit.access` | The local access guard and the open health check |
| `labkit.sessions` | One memory-only session per browser |
| `labkit.runs` | The run lifecycle on disk, and Tumult in its own process group |
| `labkit.run_api` | The status, lesson and run routes |
| `labkit.manifest` | The lesson manifest, read and checked at start |
| `labkit.tutor` | The tutor hook; each lab brings its prompt and context |
| `labkit.shell` | The web shell assets at `/kit` |
| `labkit.testing` | Test helpers for a lab's compose file |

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
| `experiment` | The experiment file, relative to the manifest. It must be inside the folder of the manifest. |
| `parameters` | Optional. The values a learner may set, each with a `min`, a `max` and a `default`. The default lies in the range. |
| `phases` | The steps of a run, in order, each with an `id` and a `title`. No two steps share an id. |
| `checks` | Tests of the run journal, each with a `fact`, an `op` and a `value` |

Any other field is refused, unless the lab adds it (see below).

### Checks

A check compares one fact of the run journal with a value. The facts have
the names that `scripts/check-proof-journals.py` gives them.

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
from labkit.manifest import Lesson, Manifest, load_manifest


class ChaosLesson(Lesson):
    fault: Literal["latency", "http-errors"]


manifest = load_manifest(Path("lessons.json"), Manifest[ChaosLesson])
lesson = manifest.lesson("latency")  # a ValueError for an unknown id
values = lesson.parameter_values({"rate_rps": 20})  # a ValueError outside a range
failed = lesson.failed_checks({"status": "completed", "rollbacks": 1})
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
