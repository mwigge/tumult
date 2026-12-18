---
title: SQL guide
parent: Reference
nav_order: 6
summary: "For contributors: where the SQL of the lake lives, bound values, the shared rules, the query builder, schema steps, the SQL corpus and store errors"
---

# SQL guide

For contributors. How the code of Tumult reads and writes the lake, and the
checks that hold it. Which tables there are and how they link is on
[What the lake holds](../operate/lake-tables.md). How the lake upgrades is
on [The lake and its upgrades](../operate/lake.md).

```mermaid
flowchart LR
  accTitle: Where a statement lives and what checks it
  accDescr: A statement is a named const, a function that builds it, or a sea-query statement for a reader whose filters a request chooses. A test of each crate prepares every statement on a fresh lake and keeps its text in the SQL corpus file. CI lints the corpus with sqlfluff. A script fails on a value quoted into SQL by hand.
  const["Named const"] --> test
  fn["Function that<br/>builds a statement"] --> test
  built["sea-query statement<br/>of a dynamic reader"] --> test
  test["Corpus test:<br/>prepare on a fresh lake"] --> kept["tests/golden/<br/>sql-corpus.sql"]
  kept --> lint["sqlfluff"]
  src["Rust sources"] --> quoting["check-sql-quoting.py"]
```

## Where SQL lives

| Crate | Statements | Corpus |
|---|---|---|
| tumult-lake | `tumult-lake/src/sql/`, one file for each area. Tables and views in `tumult-lake/src/schema/`. Schema steps in `tumult-lake/src/migrate/` and `tumult-lake/migrations/` | `tumult-lake/tests/golden/sql-corpus.sql` |
| tumult-api | `tumult-api/src/sql.rs` | `tumult-api/tests/golden/sql-corpus.sql` |
| tumult-graph | `tumult-graph/src/sql.rs` | `tumult-graph/tests/golden/sql-corpus.sql` |

- A statement is a named const. A statement with a part chosen at run time
  is a function that builds it.
- Never pass a literal straight to `execute` or a query.
- Only a reader whose filters or sort a request chooses uses the
  [builder](#the-builder). All other SQL stays as text.

```rust
// tumult-lake/src/sql/runs.rs
pub(crate) const SET_GAMEDAY: &str = "UPDATE runs SET gameday_id = ? WHERE id = ?";

// tumult-lake/src/runs.rs
self.conn
    .execute(sql::runs::SET_GAMEDAY, params![gameday_id, run_id])?;
```

Some report queries in other crates, such as tumult-compliance and the jobs
of `tumultd`, are not in a corpus yet.

## Values are always bound

A value from a request, a row or a file is a bound parameter, never part of
the text.

| Case | How |
|---|---|
| A fixed statement | `?` placeholders, values in `params![...]` |
| A statement built from parts | Ask `tumult_lake::bind::Binds` for the placeholder of each value: `$1`, `$2` |
| A list of environments | `tumult_lake::scope::in_list` binds each name |
| A search | Bind a pattern from `like_contains` or `like_exact` with `ILIKE ... ESCAPE '\'` |
| A name of a table or column | Text, only from a fixed list in the code |

```rust
let mut binds = Binds::new();
let env = scope::in_list("target_environment", &scopes, &mut binds);
// env:   Some("target_environment IN ($1, $2)")
// binds: ["prod", "dev"]
```

`scripts/check-sql-quoting.py` fails on a value quoted into SQL by hand. It
runs in CI and in `make precommit`. A file that must write a value as SQL
text is listed in the script, with its reason.

## Shared rules of the lake

Each rule lives once, in tumult-lake. Use it; do not write it again.

| Rule | Use |
|---|---|
| The verdict of a run | `run_verdict(status)` in Rust, `run_verdict_sql(column)` in SQL |
| The pass rate | `run_pass_rate_sql(verdict)`: the runs that passed among the runs that passed or failed. NULL when none did |
| How a run ended | `run_outcome_sql(root, log)`: its root span, then its completion log |
| The environment of a run | `run_environment_sql(run, telemetry)`, with `run_telemetry_join_sql(run, telemetry)` |
| The root of a run | The view `run_roots` for runs. `run_root_sql(span)` on `spans` for the trace of a run |
| The completion of a run | `run_completion_join_sql(root, log, since)` |
| The recovery time of a run | `measured_recovery_sql(seconds)`: a stored 0 measured nothing, so it reads as NULL. Tumult 3.0.3 and older wrote 0 for a run that saw no outage. `measured_verdict_sql(verdict)` reads the verdict on such a time as `inconclusive`. The views `run_roots` and `dr_tests` use it |

```mermaid
flowchart LR
  accTitle: The verdict of a run
  accDescr: A completed run is a pass. A deviated, failed or halted run is a fail. An aborted or interrupted run is no evidence, and it is in neither part of the pass rate.
  completed --> pass["pass"]
  deviated --> fail["fail"]
  failed --> fail
  halted --> fail
  aborted --> none["no evidence:<br/>not in the pass rate"]
  interrupted --> none
```

```rust
// The pass rate of the runs s, with their completion logs l.
let verdict = tumult_lake::run_verdict_sql(&tumult_lake::run_outcome_sql("s", "l"));
let pass_rate = tumult_lake::run_pass_rate_sql(&verdict);
```

Never count `status = 'completed'` over all runs: an aborted run proves
nothing, so it is not a failure.

## The builder

A reader whose filters or sort a request chooses builds its statement with
sea-query 1.0. `tumult_lake::query` renders it for DuckDB and binds its
values.

| Item | What it does |
|---|---|
| `Built::select(&statement)` | Renders with the Postgres builder: each name in double quotes, each value as `$n`. A value of a kind it does not bind is an `UnsupportedValue` error |
| `query::fragment(bound)` | Joins a text fragment with its own `Binds`, such as a scope. Its `$n` are numbered again for the whole statement |
| `query::ilike(expr, pattern)` | `expr ILIKE $n ESCAPE '\'`, with the pattern bound |
| `query::table(sql, alias)` | Joins a rule of the lake written as a query, such as `RUN_TELEMETRY_SQL`, as a table |

A rule of the lake joins a built statement in parts: `RUN_COMPLETIONS` on
`run_completion_on_sql`, `RUN_TELEMETRY_SQL` on `run_telemetry_on_sql`,
and `run_completions_since_sql` through `query::table`. The
`sql_corpus()` of a built reader renders it with fixed sample filters.

From the experiments list (`tumult-api/src/handlers/experiments.rs`), cut
short:

```rust
let mut binds = Binds::new();
if let Some(sql) = scope::in_list(&env, scopes, &mut binds) {
    filters.push(fragment(Bound { sql, binds }));
}
if let Some(target) = &params.target {
    filters.push(branch.col("target_system").eq(target.as_str()));
}
if let Some(q) = &params.q {
    filters.push(ilike(branch.col("experiment_name"), like_contains(q)));
}
// ...
statement.limit(LIST_LIMIT);
Built::select(&statement)
```

Every value of a built statement is bound, the time window and the limit
too. Run it with `reader.query_json_rows_bound(&built.sql, &built.params)`.

**Read a map with a bound key as `map_extract_value(map, $1)`.** The
builder reads text in square brackets as a quoted name, so `map[$1]` would
not be a placeholder. `map_extract_value` reads what `map[key]` reads.

## Add a schema step

A change to the tables is a new step. A step never changes once it
shipped: its checksum is in the ledger of every lake that ran it.

```mermaid
flowchart TD
  accTitle: How to add a schema step
  accDescr: Write the SQL file of the step, add the step to STEPS and raise the version, pin its checksum, place a new table in the export, write the catalog and the corpus again, then run the shape tests of every shipped lake.
  file["1. migrations/V29__name.sql"] --> steps["2. Add to STEPS,<br/>raise the version"]
  steps --> pin["3. Pin the checksum"]
  pin --> export["4. A new table:<br/>export or leave out"]
  export --> bless["5. TUMULT_BLESS=1:<br/>catalog and corpus"]
  bless --> shapes["6. Shape tests:<br/>every shipped lake upgrades"]
```

A real step, step 34, has three parts:

| Part | Where | What it holds |
|---|---|---|
| The SQL | `tumult-lake/migrations/V34__slo_band_at_start.sql` | `ALTER TABLE run_slo_impacts ADD COLUMN IF NOT EXISTS band_at_start VARCHAR;`, with a comment that says why |
| The step | `STEPS` in `tumult-lake/src/migrate/mod.rs` | `number: 34`, `name: "slo band at start"`, the SQL by `include_str!` |
| The catalog | `tumult-lake/tests/golden/catalog.txt` | The new line `column run_slo_impacts 8 band_at_start VARCHAR NULL`, and `schema_meta version 34` |

1. Write `tumult-lake/migrations/V29__<name>.sql`: the step name, with `_`
   for each space. A step that must rewrite data is a Rust function
   (`Action::Rust`), with every SQL text it runs listed for the checksum.
2. Add the step to `STEPS` in `tumult-lake/src/migrate/mod.rs`, and raise
   `CURRENT_SCHEMA_VERSION` in `tumult-lake/src/schema/mod.rs` to its
   number. A test fails when the two differ, or when a file under
   `migrations/` is not the SQL of its step.
3. Pin the checksum of the step in `the_checksum_of_each_step_is_pinned`
   (`tumult-lake/src/migrate/tests.rs`).
4. A new table goes into `TABLES` (the portable export) or `EXCLUDED` in
   `tumult-lake/src/lake.rs`. A test fails on a table that is in neither.
5. Write the kept files again and read their diff:

   ```sh
   TUMULT_BLESS=1 cargo test -p tumult-lake --test lake_shapes   # tests/golden/catalog.txt
   TUMULT_BLESS=1 cargo test -p tumult-lake -- sql_corpus         # tests/golden/sql-corpus.sql
   ```

   The diff of `tumult-lake/tests/golden/catalog.txt` is the schema change
   that review reads.
6. Run `cargo test -p tumult-lake --test lake_shapes`. Each shape in
   `tumult-lake/tests/shapes` is a lake that a release made. Each must
   upgrade to the kept catalog and keep its rows. The tests in
   `tumult-lake/tests/schema_ledger.rs` name the steps a lake runs: add
   the new one.

## The SQL corpus

tumult-lake, tumult-api and tumult-graph each keep every statement they run
in `tests/golden/sql-corpus.sql`, under the file and the item that hold it.

- Each file lists its statements in a `sql_corpus()` function, with
  `tumult_test_utils::sql_statements!`. A builder is listed with fixed
  sample arguments. A fragment is listed inside a statement with
  `sql_fragment!`.
- A test of the crate prepares every statement on a fresh lake, so a wrong
  table or column fails with the name of its statement. Then it compares
  the text with the kept file.
- `.unlinted(reason)` keeps a statement that sqlfluff cannot parse (ATTACH,
  DETACH, COPY FROM DATABASE, the MAP literal) as comment lines.
  `.unprepared(reason)` leaves out of the prepare a statement that cannot
  run on a fresh lake. The reason is written in the kept file.

```sh
# Write the kept file again, then read the diff before you commit it.
TUMULT_BLESS=1 cargo test -p tumult-lake -- sql_corpus

# The lint of CI and make precommit.
.quality-venv/bin/sqlfluff lint --config .sqlfluff-corpus */tests/golden/sql-corpus.sql
```

`.sqlfluff-corpus` uses a placeholder templater that reads both `?` and
`$1`. A rule the corpus does not follow is left out there, with its reason.
Keyword names that are API keys, such as `value` and `name`, are allowed
in that file, never renamed.

## Store errors

A `StoreError` has a kind. Act on the kind, never on the text of the
message.

| `StoreErrorKind` | When |
|---|---|
| `Constraint` | A key of the schema does not hold |
| `Conflict` | Another transaction changed the same row first |
| `Refused` | The lake refused the change by one of its rules |
| `NotFound` | The row asked for does not exist |
| `Lock` | Another process holds the lake |
| `Catalog` | The statement names a table or column the lake lacks |
| `Io` | Reading or writing a file failed |
| `Fatal` | DuckDB stopped the database. Every later statement on it fails too |
| `Other` | Anything else |

`error.is_fatal()` is true for `Fatal`: open the lake again. The ingest
writer of the daemon does that. The API answers by kind in `store_error`
(`tumult-api/src/error.rs`), after a 403 for a self-approval:

```rust
match error.kind() {
    StoreErrorKind::Refused => conflict(error.to_string()),
    StoreErrorKind::NotFound => not_found(error.to_string()),
    StoreErrorKind::Constraint | StoreErrorKind::Conflict => {
        conflict("the change conflicts with stored data")
    }
    _ => internal(error.to_string()),
}
```

The kind of a DuckDB error is read from the start of its message, in one
place: `DUCKDB_PREFIXES` in `tumult-lake/src/error.rs`. A new message
there comes with a test in `tumult-lake/tests/store_errors.rs` that makes
the error happen on a real lake. A failed schema step is a
`StoreError::Migration` that names the step.

## See also

- [CONTRIBUTING.md](https://github.com/mwigge/tumult/blob/main/CONTRIBUTING.md#the-sql-corpus):
  the gates every change passes.
- [The lake and its upgrades](../operate/lake.md): the schema version, the
  ledger, the copy before an upgrade and the writer lock.
