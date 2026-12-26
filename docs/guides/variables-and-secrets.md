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
    accDescr: Values from --var, configuration and secrets fill the placeholders of the file. On the CLI, process and script steps also get them as environment variables. The journal keeps no value.
    var["tumult run --var name=value"] --> fill
    config["configuration: env or inline"] --> fill
    secrets["secrets: env or file"] --> fill
    fill["${name} in the file is filled in"] --> steps["on the CLI, process and script steps also get TUMULT_CONFIG_* and TUMULT_SECRET_*"]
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

The name of a configuration value, of a secret group and of a secret is
plain: a letter or `_`, then letters, digits, `_` and `-`. A file with
another name is refused, with the line of the name. A `--var` name is plain
names joined by dots, such as `region` or `config.zone`.

A `file` secret is the text of the file without its last line ending. Most
editors and `echo` end a file with a newline that is not part of the secret,
so Tumult drops one `\n` or one `\r\n` at the end, and nothing more. For a
secret that must end with a newline, end the file with two.

## On the daemon and MCP

A run of the daemon or of the MCP server reads a variable or a secret file of
its host only when the tool policy of the operator lists it. Without a list
it reads none, and the run is refused before it starts.
[Server values](../security/server-values.md) shows where such a value may
land, with a diagram and a worked example.

```bash
tumult tools allow-env CHAOS_DB_HOST --policy /etc/tumult/tools.toon
tumult tools allow-secret-folder /etc/tumult/secrets --policy /etc/tumult/tools.toon
```

A secret folder may not be `/`, `/proc`, `/sys`, `/dev` or another file
system of the kernel. It may not be `/etc`, `/home`, `/root`, `/var`,
`/run` or the temp folder as a whole (a folder below one is fine), or the
home folder of a user. On macOS it may not be `/Users`, `/private`, `/System`
or `/Library` as a whole either. It may not hold, lie above or lie in a file or a
folder of Tumult: the policy file, the folder `.tumult` of the home (found
as the lake finds it, also when `HOME` is unset), the lake, each file a
`TUMULT_` or `KRONIKA_` setting names (a relative path is taken from the
working folder), the key and certificate files of the OTLP exporter, and the
workspace of the MCP server. A file that is not there yet is judged by its
nearest folder that is.

Root or the user of the service owns the folder and each folder on the
way to it, and no other user may write them. The listed folder itself may
be one that others may write only when it is sticky. A secret file must be
a regular file with one name, owned by root or the user of the service, of
at most 64 KiB, in a folder no other user may write. Each folder and link
on the way from the listed folder to the file is owned by root or the user
of the service, and a link leads only to a place in the listed folder.
`allow-secret-folder` and each read check the same rule.

A file written as `/var/run/secrets/app/token` is in the listed folder
`/run/secrets/app` when `/var/run` leads to `/run`.

| Layout | What the service sees | Entry to write |
|---|---|---|
| Kubernetes secret volume | A sticky mount folder of root with `..data` and one link per key | The mount folder, for example `/var/run/secrets/app` |
| Docker swarm secret | Files of root, mode 0444, in `/run/secrets` | `/run/secrets` |
| Compose bind mount | The folder and files of the user who made them on the host | Refused unless root or the user of the service owns them: change the owner on the host |

When a listing is fixed after a run could not roll back, an admin runs the
pending rollback again with **Retry the rollback** on the page of the run, or
with `tumult rollback retry <run-id>`; see
[Runs and approvals](../architecture/runs-and-approvals.md#settle-a-failed-rollback-in-krönika).

Such a value may fill only the value of a step argument or of a step env
entry, never a title, a name or an id. A step gets it only there: the
daemon and MCP give no `TUMULT_CONFIG_*` or `TUMULT_SECRET_*` variable. A
`TUMULT_*`, `TUMULTD_*` or `KRONIKA_*` variable (but `TUMULT_ENVIRONMENT`)
and a header, a key or a certificate file of the OTLP export are never read.
`tumult run` reads your environment as before.

What to assume about a value you list:

| You list | Assume |
|---|---|
| A variable under `env_names` | Every caller who may submit runs can put its value in a step |
| A folder under `secret_sources` | Every caller who may submit runs can put each file in it in a step |
| Any of them | A step can print the value, and the output of a step is in the journal |
| A cloud credential, `KUBECONFIG`, `SSH_AUTH_SOCK` or `DOCKER_HOST` under `step_env` | Every step of every run gets it, and so the rights it gives |

### After the upgrade

A step and a load driver start with `HOME` and `TMPDIR` in a folder of
their run, so a file in the home folder of the service is not read. List
what your steps use with `tumult tools allow-step-env <NAME> --policy <file>`:

| Tool | What it read | Entry |
|---|---|---|
| Docker and Pumba | `~/.docker/config.json`; the socket of rootless Docker | `DOCKER_CONFIG` (the folder of `config.json`); `DOCKER_HOST`, such as `unix:///run/user/1000/docker.sock` |
| Postgres | `~/.pgpass`, `~/.pg_service.conf`, `PG*` | `PGPASSFILE`, `PGSERVICEFILE`, and each `PG*` name you set |
| MySQL | `~/.my.cnf` | none: give the `mysql_password` argument of the step, or put the options in `/etc/mysql/conf.d/` |
| Redis | `REDISCLI_AUTH` | `REDISCLI_AUTH`, or the `redis_auth` argument of the step |
| Kubernetes | `~/.kube/config` | `KUBECONFIG` (the path of the file) |
| k6 and oha | a proxy of the service | `HTTPS_PROXY`, `HTTP_PROXY`, `NO_PROXY` |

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

On the CLI, `process` and `script` steps also get each value as an
environment variable:

| Value | Variable of the step |
|---|---|
| `${config.retries}` | `TUMULT_CONFIG_RETRIES` |
| `${secrets.db.password}` | `TUMULT_SECRET_DB_PASSWORD` |

A value the step sets itself wins over them. A name that is not a valid shell
name after upper casing is skipped, with a warning. `native` steps get none,
and on the daemon and MCP no step gets them.

## Check the placeholders

`tumult validate` refuses a `${...}` that nothing fills, so no run sends one
to a step as it stands. Give it the values of the run. `tumult run` makes the
same check before its first step.

```bash
tumult validate --var name=value experiment.toon
```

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
