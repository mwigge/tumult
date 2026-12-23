---
title: Set up a daemon after the upgrade
parent: Security
nav_order: 3
summary: "The steps an operator takes after the upgrade to 3.1.2, so the runs of the daemon and the MCP server start again"
---

# Set up a daemon for experiments after the upgrade to 3.1.2

From 3.1.2 the daemon and the MCP server run only the tools Tumult
provides, and reach only what the operator lists. A run that worked on
3.1.1 may now be refused before its first step. These four steps list what
your runs need. For every other change of the upgrade, see
[Upgrade from 3.1.1 to 3.1.2](upgrade-to-3-1-2.md).

```mermaid
flowchart LR
    accTitle: Four steps after the upgrade
    accDescr: Find what the experiments use, write one entry for each in the tool policy file, check that the service takes the file, and run one experiment in a test environment. A refused run starts no step and names what to add, so the last two steps repeat until no step is refused.
    find[Find what your experiments use] --> write[Write the entries]
    write --> check[Check the service takes the file]
    check --> run[Run one experiment]
    run -->|refused| write
    run -->|runs| done[Done]
```

## What changed for a daemon

| Before 3.1.2 | From 3.1.2 | What you do |
|---|---|---|
| Any `process` step ran | Only under an exact `allow_steps` entry | Move it to a tool, or `tumult tools allow-step` |
| Plugins came from `./plugins`, `~/.tumult/plugins` and `TUMULT_PLUGIN_PATH` | Bundled plugins are in the binary; your own need `allow_plugins` | Add `arguments` and `programs` to the manifest, then `tumult tools allow-plugin <folder>` |
| A step could name any host | On a service, each host, address, container and namespace is listed | `tumult tools allow-target`, `allow-host` |
| A step of `tumult-cloud` ran | On a service, each function is listed | `tumult tools allow-cloud` |
| A function that drops data or acts on the host of the service ran | Only under a `service_functions` entry | `tumult tools allow-function` |
| A run read any variable and file of the host | Only listed ones | `tumult tools allow-env`, `allow-secret-folder` |
| A step got the environment of the service | A small one, and `HOME` in a folder of its run | `tumult tools allow-step-env` for `DOCKER_HOST`, `KUBECONFIG`, `PGPASSFILE` |
| Any k6 script ran | A bundled one, or one in a listed folder | `tumult tools allow-load-folder <folder>` |
| A k6 script imported any file of the host | Only files of its own listed folder, at most 2000 files and 64 MiB | Keep the scripts and their modules in [one small folder](tool-policy-file.md#load_scripts) |
| `approve` and `break-glass` took no pin | They need the `pin` and the `binding` of the request you read | Change your own scripts: [the body](../reference/http-api.md#runs-and-approvals) |
| An approval held after a tool changed | The run [waits for a new approval](../architecture/runs-and-approvals.md#what-an-approval-binds) | Approve it again |
| A `process` step could name a growing log as an argument | Its run [can not be approved](../architecture/runs-and-approvals.md#a-file-that-keeps-changing) | Let the program open the log itself |

## 1. Find what your experiments use

`tumult validate` judges by the rules that hold on every seat: `process`
steps, SSH commands, plugins of your own, images, and the names and forms
of arguments. Run it on each experiment the daemon runs:

```bash
for file in experiments/*.toon; do tumult validate "$file" || echo "refused: $file"; done
```

Each refusal names the step and the rule:

```text
error: 1 step is refused by the tool policy:
  activity 'shop-health': a process step runs only under an exact allow_steps entry of the tool policy
An admin allows one exact process step with: tumult tools allow-step <experiment file> <activity name>
```

The rules of a service (targets, hosts, namespaces, cloud functions,
values of the host) are not in `tumult validate`. Read them off the
steps:

| A step names | Such as | List it under |
|---|---|---|
| A URL of `tumult-http`, or of an `oha` load | `http://shop.internal:8080/health` | `http_hosts`: `shop.internal:8080` |
| A host, an address or a container | `pg_host: orders-db`, `container_id: orders-api` | `targets`: `orders-db`, `orders-api` |
| A Kubernetes namespace | `namespace: shop` | `targets`: `namespace:shop` |
| A cloud function | `tumult-cloud` `aws_ec2_stop_instance` | `cloud`: `aws/ec2_stop_instance` |
| A marked function ([the list](../guides/production-deployment.md#daemon-under-systemd)) | `tumult-db-redis` `flush-all` | `service_functions`: `tumult-db-redis/flush-all` |
| A drop or a restore of a database | `drop-database` with `pg_database: orders` | `service_functions`: `tumult-db-postgres/drop-database:orders` |
| A step that leaves out the target of `add-latency`, `block-dns` or `network_blackhole` | `tumult-network` `add-latency` with no `target_ip` | `service_functions`: `tumult-network/add-latency:every-address` |
| A `type: env` value | `key: CHAOS_DB_PASSWORD` | `env_names`: `CHAOS_DB_PASSWORD` |
| A `type: file` secret | `path: /run/secrets/db/password` | `secret_sources`: `/run/secrets/db` |
| A k6 script | `script: /srv/tumult/k6/checkout.js` | `load_scripts`: `/srv/tumult/k6` |
| A tool that reads a file of the home folder | `docker`, `psql`, `kubectl` | `step_env`: `DOCKER_CONFIG`, `PGPASSFILE`, `KUBECONFIG` |

The MCP tool `tumult_fault_catalog` marks each function that needs an
entry on a service, in its field `on_a_service`:

```text
tumult-db-postgres connection-count -> needs an operator entry: on a service, the argument pg_host names a target only if the targets list of the tool policy holds it. An admin adds one with: tumult tools allow-target <target>
tumult-db-postgres drop-database -> needs an operator entry: on a service, tumult-db-postgres/drop-database runs only when the operator lists it in service_functions of the tool policy. The operator adds it with: tumult tools allow-function tumult-db-postgres/drop-database --for <the pg_database of the step>
```

For a marked function the note names the exact form of its entry.

## 2. Write the entries

Run each command as the admin who owns the file, with `--policy` naming
the file the service reads:

```bash
P=/etc/tumult/tools.toon
tumult tools allow-host shop.internal:8080 --policy "$P"
tumult tools allow-target orders-db --policy "$P"
tumult tools allow-target namespace:shop --policy "$P"
tumult tools allow-cloud aws/ec2_stop_instance --policy "$P"
tumult tools allow-env CHAOS_DB_PASSWORD --policy "$P"
tumult tools allow-secret-folder /run/secrets/db --policy "$P"
tumult tools allow-step-env DOCKER_HOST --policy "$P"
tumult tools allow-load-folder /srv/tumult/k6 --policy "$P"
tumult tools allow-plugin /srv/tumult/plugins/acme-spool --policy "$P"
tumult tools allow-function tumult-db-redis/flush-all --policy "$P"
tumult tools allow-function tumult-db-postgres/drop-database --for orders --policy "$P"
tumult tools allow-step experiments/selftest.toon selftest --policy "$P"
```

Each command says what it wrote:

```text
The tool policy /etc/tumult/tools.toon now allows HTTP steps to shop.internal:8080.
The tool policy /etc/tumult/tools.toon now lets a step of a service name the target orders-db.
The tool policy /etc/tumult/tools.toon now lists CHAOS_DB_PASSWORD under env_names.
The tool policy /etc/tumult/tools.toon now lists DOCKER_HOST under step_env.
The tool policy /etc/tumult/tools.toon now lets a run on a service start tumult-db-redis/flush-all.
The tool policy /etc/tumult/tools.toon now lets a run on a service start tumult-db-postgres/drop-database:orders.
```

A plugin written for 3.1.1 needs more than its entry. Its manifest names
neither the arguments nor the programs of a function, so a step is
refused, or fails in the middle of a fault. Add both first:

```toon
    programs[1]: date
    arguments[1]:
      - name: label
        type: text
```

`allow-plugin` warns about each function that lacks one. The whole manifest,
before and after, is in
[A plugin of your own](upgrade-to-3-1-2.md#a-plugin-of-your-own).

`localhost`, `127.0.0.1` and the other names of this machine need a port,
in `targets` and in `http_hosts`: `tumult tools allow-target localhost:5432`.
Every list and its forms are in [The tool policy file](tool-policy-file.md).

`tumult tools check-host` says whether the file lists a host for HTTP
steps, and changes nothing. It takes the file as a run does, and judges a
step that carries a secret. With `--seat service` it uses the rules of a
service and reads the system file; for a file the operator names, give
it with `--policy <file>`:

```console
$ tumult tools check-host shop.internal:8080
error: The tool policy /etc/tumult/tools.toon does not list shop.internal:8080 for HTTP steps. An admin adds it with: tumult tools allow-host shop.internal:8080
$ tumult tools allow-host shop.internal:8080
The tool policy /etc/tumult/tools.toon now allows HTTP steps to shop.internal:8080.
$ tumult tools check-host shop.internal:8080
The tool policy /etc/tumult/tools.toon lists shop.internal:8080 for HTTP steps.
```

## 3. Check the service takes the file

Restart the service. When `/etc/tumult/tools.toon` is there, it is the
policy; else name the file with `--tool-policy <file>` or
`TUMULT_TOOL_POLICY`. Never both: a named file beside the system file
stops the start.

| What is wrong | What happens |
|---|---|
| The file the operator names is not there | The service does not start: `the tool policy <file> that the operator names does not exist` |
| The operator names a file while the system file is there | The service does not start: `two tool policy files are there: ... Only /etc/tumult/tools.toon rules` |
| The file breaks a rule of owner, mode or form | Every run is refused. The caller learns that the tool policy could not be taken, the rule and the line, and no path. The log line `tool_policy.not_taken` names the file in `file.path` |

A file with `localhost` and no port in `http_hosts` gives this
`error.message`; `tumult tools check-host localhost --policy <file> --seat
service` prints the whole reason:

```text
the system tool policy file is not valid at line 1
```

## 4. Run one experiment

Send one experiment to a test environment. A refused run starts no step,
and its error names every refused step at once. The MCP run tool answered
this for a step whose host and target were not listed yet:

```text
2 steps are refused by the tool policy:
  activity 'shop-health': an HTTP step on a server goes only to a host in http_hosts of the tool policy
  activity 'count-connections': on a service, the argument pg_host names a target only if the targets list of the tool policy holds it. An admin adds one with: tumult tools allow-target <target>
An admin allows HTTP steps to one host with: tumult tools allow-host <host>
```

A run with marked functions meets their entries first. With no entry,
the MCP run tool answered:

```text
3 steps are refused by the tool policy:
  activity 'flush-the-cache': on a service, tumult-db-redis/flush-all runs only when the operator lists it in service_functions of the tool policy. The operator adds it with: tumult tools allow-function tumult-db-redis/flush-all
  activity 'drop-orders': on a service, tumult-db-postgres/drop-database runs only when the operator lists it in service_functions of the tool policy. The operator adds it with: tumult tools allow-function tumult-db-postgres/drop-database --for <the pg_database of the step>
  activity 'fill-the-disk': on a service, tumult-rehearsal/fill runs only when the operator lists it in service_functions of the tool policy. The operator adds it with: tumult tools allow-function tumult-rehearsal/fill
```

<!-- Screenshot to come: docs/images/3.1.2/screenshots/run-refused-service-function.png, the run page of Krönika for a run the daemon refused because a marked function has no service_functions entry, with the allow-function command in the error. -->

With the three entries, the same run met the next list:

```text
2 steps are refused by the tool policy:
  activity 'flush-the-cache': on a service, the argument redis_host names a target only if the targets list of the tool policy holds it. An admin adds one with: tumult tools allow-target <target>
  activity 'drop-orders': on a service, the argument pg_host names a target only if the targets list of the tool policy holds it. An admin adds one with: tumult tools allow-target <target>
```

A run that is not refused runs for real, so use a test environment.

<!-- Screenshot to come: docs/images/3.1.2/screenshots/run-refused-tool-policy.png, the run page of Krönika for a run the daemon refused before its first step, with the error that names the refused step and its rule. -->

## Refusal you see: what to add

| The refusal says | Add |
|---|---|
| `a process step runs only under an exact allow_steps entry` | Move the step to a tool, or `tumult tools allow-step <experiment> <activity>` |
| `its allow_steps entry of the tool policy expired on <date>` | A new date in `expires`, or a new entry |
| `a script plugin runs only if it is bundled in the binary or in an allow_plugins folder` | `tumult tools allow-plugin <folder>` |
| `the plugin '<name>' in the admin folder <folder> changed` | `tumult tools allow-plugin <folder>` again, once you trust the new files |
| `an SSH command runs only under an exact allow_remote entry` | `tumult tools allow-step <experiment> <activity>` |
| `on a service, an SSH step runs only under an allow_remote entry` | `tumult tools allow-step <experiment> <activity>` |
| `an image runs only if it is a default of Tumult or under images` | The image under `images`, by hand |
| `an HTTP step on a server goes only to a host in http_hosts` | `tumult tools allow-host <host>:<port>` |
| `an HTTP step that carries a secret or a configuration value of type env goes only to a host in http_hosts` | `tumult tools allow-host <host>:<port>` |
| `an HTTP step on a server, or to a host under a wildcard entry, may not reach a loopback, unspecified or site-local address` | An exact entry for the host, not a wildcard |
| `on a service, the argument <name> names a target only if the targets list` | `tumult tools allow-target <target>` |
| `on a service, <plugin>/<function> runs only when the operator lists it in service_functions` | The command the refusal names, such as `tumult tools allow-function tumult-db-redis/flush-all` |
| `on a service, a step of <plugin>/<function> without the argument <name> reaches every address` | `tumult tools allow-function <plugin>/<function> --for every-address`, or give the target |
| `on a service, a step of tumult-kubernetes names a namespace of the targets list` | `tumult tools allow-target namespace:<name>` |
| `the service_functions entry "<entry>" names no pg_database` | `tumult tools allow-function <plugin>/<function> --for <database>` |
| `the service_functions entry "<entry>" can never match` | The form the refusal names after `List it as` |
| `the service_functions entry "<entry>" is listed twice` | Remove one line |
| ``the targets entry `any-address:<plugin>/<function>` is no target`` | Remove it; `tumult tools allow-function <plugin>/<function> --for every-address` |
| `on a service, the tumult-cloud function <function> runs only under an entry of the cloud list` | `tumult tools allow-cloud <provider>/<function>` |
| `on a service, the tumult-cloud function <function> destroys what it reaches` | `tumult tools allow-cloud '<provider>/<function>!'` |
| `this server reads a variable only if its tool policy lists it under env_names` | `tumult tools allow-env <NAME>` |
| `this server reads a secret file only from a folder its tool policy lists under secret_sources` | `tumult tools allow-secret-folder <folder>` |
| `the load script is refused` | `tumult tools allow-load-folder <folder>` |
| `the folder of the load script may not be used` | The change the rest of the text names. The log line `load.folder.refused` names the place |
| `the request of this run is not the one you read` | The `pin` and the `binding` of `GET /api/runs/{id}` in your script |
| `the function <plugin>/<function> needs the program <program>, and Tumult did not find it` | `tumult tools install <plugin>/<function>` on the host of the daemon, or list its folder under `step_path`. The log line `plugin.programs.missing` names the folders. See [Install the programs of a tool](install-programs.md) |
| `a step may not set PATH, a variable the loader or a shell reads first` | Remove it from the `env` of the step; `tumult tools allow-step-env <NAME>` passes it from the service |
| `the tool policy of this server could not be taken` | The rest of the text names the rule and the line. The log line `tool_policy.not_taken` names the file |

## Next

- [The tool policy file](tool-policy-file.md)
- [Server values](server-values.md)
- [Production deployment](../guides/production-deployment.md)
