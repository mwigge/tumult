---
title: Variables and secrets
parent: Run experiments
grand_parent: Guides
nav_order: 2
summary: "Run one experiment file in many places, with no secret in it"
---

# Variables and secrets

Put `${name}` in an experiment file and fill it in when the run starts. One
file then runs against dev and staging alike, and a password never sits in
the file or the journal.

```mermaid
flowchart TD
    accTitle: Where the values of an experiment come from
    accDescr: Values from --var, configuration and secrets fill the placeholders of the file, and reach process and script steps as environment variables. The journal keeps no value.
    var["tumult run --var name=value"] --> fill
    config["configuration: env or inline"] --> fill
    secrets["secrets: env or file"] --> fill
    fill["${name} in the file is filled in"] --> steps["process and script steps also get TUMULT_CONFIG_* and TUMULT_SECRET_*"]
    steps --> journal["journal: names and results, no values"]
```

## Declare the values

```toon
configuration:
  db_host:
    type: env
    key: CHAOS_DB_HOST
  retries:
    type: inline
    value: "3"
secrets:
  db:
    password:
      type: env
      key: CHAOS_DB_PASSWORD
```

| Section | Entry types |
|---|---|
| `configuration` | `env` (read the variable `key`) or `inline` (the `value` itself) |
| `secrets` | `env` (read the variable `key`) or `file` (read the file at `path`, without its last line ending) |

The values are read when the run starts. A missing variable or file stops the
run before any step runs.

A `file` secret is the text of the file without its last line ending. Most
editors and `echo` end a file with a newline that is not part of the secret,
so Tumult drops one `\n` or one `\r\n` at the end, and nothing more. For a
secret that must end with a newline, end the file with two.

## On the daemon and MCP

A run of the daemon or of the MCP server reads a variable or a secret file of
its host only when the tool policy of the operator lists it. Without a list
it reads none, and the run is refused before it starts.

```bash
tumult tools allow-env CHAOS_DB_HOST --policy /etc/tumult/tools.toon
tumult tools allow-secret-folder /etc/tumult/secrets --policy /etc/tumult/tools.toon
```

A secret file must be a regular file in a listed folder, owned by root or
the user of the service, that no other user may write, of at most 64 KiB.
Such a value may fill only the value of a step argument or of a step env
entry, never a title, a name or an id. The variables of the services of
Tumult are never read. `tumult run` reads your environment as before.

## Use them

| Write | Gets |
|---|---|
| `${name}` | The value of `tumult run --var name=value` |
| `${config.retries}` | The `retries` entry of `configuration` |
| `${secrets.db.password}` | The `password` entry of the `db` group of `secrets` |
| `$${name}` | The text `${name}`, left as it is. Use it for shell commands |

A `--var` with the full name wins: `--var config.retries=5` overrides the
`retries` configuration. When a run has a `--var`, a `configuration` or a
`secrets` section, every `${...}` in the file must have a value: the error
lists each missing name.

`process` and `script` steps also get each value as an environment variable:
`TUMULT_CONFIG_RETRIES`, `TUMULT_SECRET_DB_PASSWORD`. A value the step sets
itself wins over them. A name that is not a valid shell name after upper casing
is skipped, with a warning. `native` steps get none.

## Check the placeholders

`tumult validate` refuses a `${...}` that nothing fills, so no run sends one
to a step as it stands. Give it the values of the run:
`tumult validate --var name=value experiment.toon`. `tumult run` makes the
same check before its first step.

- With a `--var`, a `configuration` or a `secrets` section, every `${...}`
  needs a value, as in the run. A declared entry fills its `${config.*}` or
  `${secrets.*}` even when its variable or file is missing now: the run
  reads it when it starts.
- With none of them, the run leaves the text as written. A `${...}` in the
  arguments of a `process` step goes to the program, where a shell can
  expand it. One anywhere else is refused.

## Keep secrets out of the evidence

The journal records the name, status, timing and output of each step. It never
records provider arguments or environments, and the CLI never prints a
resolved value. So:

- Pass a secret through the environment of the step, or inside its arguments.
- Do not put a secret in a step name. Names are in the journal.
- Do not let the step print it. Its output is in the journal.

## Next

- [Experiment format](experiment-format.md): every section of the file.
- [Experiment scheduling](scheduling.md): a schedule sends its own values.
