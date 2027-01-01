---
title: The tool policy file
parent: Security
nav_order: 2
summary: "Every list of the tool policy file: what an entry allows, on which seat, and the command that writes it"
---

# The tool policy file

The tool policy file is the one place where an admin lets an experiment run
more than the tools Tumult provides. This page lists every list of the
file, with the command that writes an entry and an example.

```mermaid
flowchart LR
    accTitle: Where the tool policy file is found
    accDescr: The CLI reads the system file, else the file in the home folder. The daemon and the MCP server read the system file, else the file the operator names with a flag or TUMULT_TOOL_POLICY. Both there is an error: only the system file rules. An experiment, a call or a workspace never names it.
    cli[tumult run] --> sys1["/etc/tumult/tools.toon"]
    sys1 -->|not there| home["~/.tumult/tools.toon"]
    svc[tumultd or MCP] --> sys2["/etc/tumult/tools.toon"]
    sys2 -->|not there| op["--tool-policy or TUMULT_TOOL_POLICY"]
    exp[Experiment or call] -.->|never| sys1
```

## Where the file lives

| Who reads it | First file | Then | Named by |
|---|---|---|---|
| The CLI: `tumult run`, `validate`, `gameday run`, `autopilot` | `/etc/tumult/tools.toon` | `~/.tumult/tools.toon` | Nothing: these two paths only |
| `tumultd serve` | `/etc/tumult/tools.toon` | The file of the operator | `--tool-policy <file>`, else `TUMULT_TOOL_POLICY` |
| `tumult mcp serve`, `tumult-mcp` | `/etc/tumult/tools.toon` | The file of the operator | `--tool-policy <file>`, else `TUMULT_TOOL_POLICY` |

- `/etc/tumult/tools.toon` rules when it is there. If the operator names
  another file while the system file is there, the service does not
  start: move the entries you need into the system file and stop naming
  the other one. If the CLI finds `~/.tumult/tools.toon` beside the system
  file, each command that reads the policy stops: ask the admin to move
  the entries you need into the system file, then remove the home file or
  move it away. The error names both files.
- `--policy /etc/tumult/tools.toon` still works while another file is
  beside it, so an admin can read and change the file that rules.
- Something other than a file at `/etc/tumult/tools.toon`, such as a
  folder, is an error of its own: every run is refused.
- With no file, a run may use the tools Tumult provides and nothing else.
- A line that starts with `#` is a comment. The `tumult tools` commands keep
  the comments when they write the file.
- Only the operator names the file, in the command line or the
  environment of the service. An experiment, an MCP call, a workspace and
  the working folder never do. The CLI does not read `TUMULT_TOOL_POLICY`.
- A file the operator names must be there, or the service does not start.

## Who must own it

| Rule | What Tumult checks |
|---|---|
| Kind | A regular file. A link is followed, and the file it leads to is judged too |
| Owner | Root, or the user that reads it (the user of the service, or you on the CLI) |
| Mode | No write bit for the group or others, such as `0644` or `0600` |
| Folders | Each folder up to `/` belongs to root or that user, and no one else may write it. A folder higher up than the folder of the file may be sticky, as `/tmp` is |
| Content | UTF-8 TOON. A field the reader does not know refuses the file |

A file that breaks a rule refuses every run. A caller of the daemon or of
MCP learns that the tool policy could not be taken, which file (the
system file or the file the operator names), the rule it breaks and, for
a file that is not valid, its line. It never learns the path or a word of
the file. The log line `tool_policy.not_taken` names the file in
`file.path`, with the rule and the line in `error.message`. It holds no
word of the file either: open the file at that line.

```bash
sudo install -d -o root -g root -m 0755 /etc/tumult
sudo install -o root -g root -m 0644 tools.toon /etc/tumult/tools.toon
```

## The lists at a glance

| List | Allows | Seat | Command that writes it |
|---|---|---|---|
| [`allow_steps`](#allow_steps) | One exact `process` step | Both | `tumult tools allow-step` |
| [`allow_remote`](#allow_remote) | One SSH command, or the host of `run_tool` | Both | `tumult tools allow-step` |
| [`allow_plugins`](#allow_plugins) | A script plugin folder of your own, by digest | Both | `tumult tools allow-plugin` |
| [`images`](#images) | An image the operator sets for Pumba or Kubernetes | Both | None: edit the file |
| [`http_hosts`](#http_hosts) | The hosts of HTTP steps | Both, more on a service | `tumult tools allow-host` |
| [`targets`](#targets) | Hosts, addresses, containers and namespaces a step names | Service | `tumult tools allow-target` |
| [`cloud`](#cloud) | One function of `tumult-cloud` | Service | `tumult tools allow-cloud` |
| [`service_functions`](#service_functions) | A bundled function that drops data or acts on the host of the service | Service | `tumult tools allow-function` |
| [`env_names`](#env_names) | A variable of the service that a run may read | Service | `tumult tools allow-env` |
| [`secret_sources`](#secret_sources) | A folder of secret files a run may read | Service | `tumult tools allow-secret-folder` |
| [`step_env`](#step_env) | A variable of Tumult that every step gets | Both | `tumult tools allow-step-env` |
| [`step_path`](#step_path) | The folders a step finds its programs in | Both | None: edit the file |
| [`install_in`](#install_in) | A run installs the packages its bundled tools lack | Both | None: edit the file |
| [`load_scripts`](#load_scripts) | A folder of k6 scripts | Service | `tumult tools allow-load-folder` |

Each `tumult tools allow-*` command takes `--policy <file>`. Without it,
it writes the file the CLI reads, else `~/.tumult/tools.toon`. Run it as
the admin who owns the file. It keeps the owner and the mode of a file it
writes again, writes under a lock, and refuses to write
`~/.tumult/tools.toon` while `/etc/tumult/tools.toon` is there.

Each list takes every TOON form: inline with commas, pipes or tabs, a
table, or one item a line. A bad item is refused with its own line.

## `allow_steps`

One `process` step, exactly as the run fills it in. A step with any other
program, argument or variable is refused.

| Field | Type | What it means | Example |
|---|---|---|---|
| `program` | text, required | The `path` of the step | `/usr/local/bin/orders-check` |
| `arguments` | list of text | Every argument, in order | `["--quick"]` |
| `env` | map of text | Every `env` entry of the step | `REGION: eu-north-1` |
| `expires` | `YYYY-MM-DD` | The last day the entry holds | `2027-03-31` |
| `added_by` | text | The `USER` of the command that wrote it: a note, not a proof | `ops-admin` |
| `reason` | text | Why it is there | `orders team health tool` |

The command fills in the step as the run does and writes the result:

```console
$ ORDERS_REGION=eu-north-1 tumult tools allow-step selftest.toon selftest \
    --policy /etc/tumult/tools.toon --store-values-in-clear config.region
The tool policy /etc/tumult/tools.toon now allows step 'selftest' of selftest.toon.
```

```toon
allow_steps[1]:
  - program: /usr/local/bin/orders-selftest
    arguments[2]: "--quick","--region=eu-north-1"
    added_by: ops-admin
```

Without `--store-values-in-clear`, a value from the environment or a
`--var` is not written, and the command says where it comes from:

```text
error: 'selftest' takes config key 'region' (the environment variable ORDERS_REGION) from outside the experiment. The policy file /etc/tumult/tools.toon would keep each value in clear, and only its owner can read it. To keep them there, pass --store-values-in-clear config.region
```

A step with a secret in its command is refused:

```text
error: 'selftest-with-password' holds a secret in its command, which a policy file must not keep: read the secret from its TUMULT_SECRET_* environment variable
```

On a service a step may still not set a setting of the operator, such as
`TUMULT_FILES_DIR`, under an entry.

## `allow_remote`

One SSH command on one host, for `tumult-ssh` `execute`. `run_tool` needs
only the host part.

| Field | Type | What it means | Example |
|---|---|---|---|
| `host` | text, required | The host the step logs in to | `app-01.internal` |
| `user` | text | The user it logs in as. An entry without a user allows no call | `chaos` |
| `port` | number | The SSH port, 22 when left out | `22` |
| `command` | text, required | The command, exactly as the step sends it | `systemctl is-active orders` |
| `key_file` | text | The key file the step names, if it names one | `/etc/tumult/keys/chaos` |
| `accept_any_host_key` | true or false | The step may take any host key | `false` |
| `trust_on_first_use` | true or false | The step may trust a key on first use | `false` |
| `added_by`, `reason` | text | Who and why | |

| Function | Person at the terminal | A service |
|---|---|---|
| `execute` | An exact entry | An exact entry |
| `run_tool` with the agent key and known hosts | No entry | An entry for its host, user and port |
| `run_tool` with a key file or another host key check | An entry for its host | An entry for its host |

`tumult tools allow-step <experiment> <activity>` writes this entry for an
SSH step.

## `allow_plugins`

A folder that holds a script plugin of your own, with the digest of its
files. See [How to add a tool](add-a-tool.md). The plugin may not take
the name of a plugin of Tumult, native or bundled: `allow-plugin` and the
loader refuse it, and only that plugin. A function of it may not use
`entry_names` or a target with `absent: all`: those forms are for the
bundled functions only, and the loader refuses the plugin.

| Field | Type | What it means | Example |
|---|---|---|---|
| `folder` | path from `/`, required | The folder that holds `plugin.toon` | `/srv/tumult/plugins/acme-queue` |
| `tree_sha256` | 64 hex digits, required | The digest of its files | `3f1c...` |
| `added_by`, `reason` | text | Who and why | |

## `images`

An image that a step starts when the operator sets one in place of the
default: `TUMULT_PUMBA_IMAGE`, `TUMULT_STRESS_IMAGE`,
`TUMULT_K8S_NETEM_IMAGE` or `TUMULT_K8S_STRESS_IMAGE`. The default images
need no entry. The name must match the setting exactly.

```toon
images[1]: "registry.internal/chaos/pumba:0.11.6"
```

## `http_hosts`

The hosts an HTTP step of `tumult-http` may call. The rules are in
[tumult-http](../plugins/tumult-http.md).

| Entry | Holds | Example |
|---|---|---|
| A name | That name, every port | `shop.internal` |
| A name and a port | That port only | `"shop.internal:8080"` |
| `*.` and two labels or more | Each name under it, not the suffix | `"*.svc.internal"` |
| An IPv4 or IPv6 address | That address | `"10.0.0.7:8080"`, `"[fd00::7]:443"` |

| Seat | Needs an entry |
|---|---|
| Person at the terminal | A step that carries a secret or a configuration value of type env |
| A service | Every HTTP step, and the URL of an `oha` load |

On a service an entry for this machine (`localhost`, `127.0.0.1`,
`host.docker.internal` and the other names of this machine) names its
port, or the service refuses the file.

## `targets`

On a service, each argument that names a host, an address, a container or
a namespace must match an entry. The manifest of each tool says which
arguments name a target. The full rules are in
[Targets a service may reach](../plugins/index.md#targets-a-service-may-reach).

| Entry | Holds | Example |
|---|---|---|
| A name or an address | Every port | `demo-postgres` |
| With `:port` | That port only | `"localhost:5432"` |
| A range of `/8` or longer (`/32` for IPv6) | Every address in it | `10.20.0.0/16` |
| A prefix and `*` | Container names only | `"demo-*"` |
| `namespace:<name>` | One Kubernetes namespace | `"namespace:shop"` |

A step that leaves out a target whose absence reaches every address needs
a [`service_functions`](#service_functions) entry `:every-address`, not a
target. The old form `any-address:<plugin>/<function>` refuses the file,
and the refusal names the command that writes the new entry.

## `cloud`

On a service, each function of `tumult-cloud` that a step may call with
the cloud account of the service. See
[Cloud functions](../plugins/index.md#cloud-functions).

| Entry | Example |
|---|---|
| `<provider>/<function>` | `"aws/ec2_stop_instance"` |
| A function that destroys ends in `!` | `"aws/ec2_terminate_instance!"` |
| A function that starts a template names it | `"aws/fis_start_experiment:EXT1a2b3c4d"` |

## `service_functions`

On a service, each function whose manifest marks it
`on_a_service: listed`: a bundled one, or one of a plugin of an
`allow_plugins` folder. Such a function drops data on purpose or acts on
the host of the service, such as `tumult-db-redis` `flush-all` or
`tumult-rehearsal` `fill`. The [production guide](../guides/production-deployment.md#daemon-under-systemd)
lists every one, with why. The CLI needs no entry, but a bad entry refuses the file there too.

| Entry | Allows | Example | Command |
|---|---|---|---|
| `<plugin>/<function>` | Every step of the function. For the three functions of the next row, only a step that names its target | `tumult-db-redis/flush-all` | `allow-function tumult-db-redis/flush-all` |
| `<plugin>/<function>:every-address` | Also a step that leaves out its target. Only `add-latency` and `block-dns` of `tumult-network`, and `network_blackhole` of `tumult-windows` | `"tumult-network/add-latency:every-address"` | `allow-function tumult-network/add-latency --for every-address` |
| `<plugin>/<function>:<database>` | A step on this one database. Only `drop-database` and `restore` of `tumult-db-postgres`, and the plain entry of these two is refused | `"tumult-db-postgres/drop-database:orders"` | `allow-function tumult-db-postgres/drop-database --for orders` |

```console
$ tumult tools allow-function tumult-db-postgres/drop-database --for orders --policy /etc/tumult/tools.toon
The tool policy /etc/tumult/tools.toon now lets a run on a service start tumult-db-postgres/drop-database:orders.
$ tumult tools allow-function tumult-db-redis/flush-all --policy /etc/tumult/tools.toon
The tool policy /etc/tumult/tools.toon now lets a run on a service start tumult-db-redis/flush-all.
$ tumult tools allow-function tumult-db-redis/flush-all --policy /etc/tumult/tools.toon
The entry tumult-db-redis/flush-all is already listed in the tool policy /etc/tumult/tools.toon.
```

```toon
service_functions[2]: "tumult-db-postgres/drop-database:orders","tumult-db-redis/flush-all"
```

The reader refuses an entry that can never match, and names the form that
works:

| Entry | Refused because |
|---|---|
| `tumult-db-postgres/restore` | `names no pg_database: an entry of tumult-db-postgres/restore allows one, as tumult-db-postgres/restore:<pg_database>` |
| `tumult-db-postgres/drop-database:Orders` | `can never match: a step of tumult-db-postgres/drop-database gives a pg_database that matches [a-z_][a-z0-9_]{0,62}, at most 63 long` |
| `tumult-db-redis/flush-all:orders` | `can never match: tumult-db-redis/flush-all binds no argument to its entries, so an entry names no value. List it as tumult-db-redis/flush-all` |
| `tumult-db-redis/flush-all:every-address` | `can never match: no step of tumult-db-redis/flush-all leaves out a target whose absence reaches every address` |
| The same entry twice | `the service_functions entry "tumult-db-redis/flush-all" is listed twice. Keep one` |
| `flush-all` | `is not one plugin/function, such as tumult-db-postgres/exhaust-connections` |

`allow-function` refuses the same entries, adds the command that works,
and refuses a function that needs no entry:

```text
error: tumult-db-redis/redis-ping needs no entry: a run on a service starts it as it is
```

An entry of a bundled plugin, script or native, that names a function
the plugin does not have, such as `tumult-db-redis/flush`, refuses the
file with its line, on both seats. A system file that several hosts
share must name only functions that the Tumult of every host has. An
entry of a plugin of an `allow_plugins` folder is taken; the daemon and
the MCP server log `tool_policy.function_unknown` at start when no plugin
of the policy holds the function.

On a service the judge meets this entry before any other list. A caller
without it learns the entry it needs, never whether its target is listed.

## `env_names`

On a service, each variable of the service that a run may read for a
configuration value or a secret of type env, by its exact name. See
[Server values](server-values.md).

```toon
env_names[2]: CHAOS_DB_HOST, CHAOS_DB_PASSWORD
```

A variable of Tumult or of its services is never read, also when listed.

## `secret_sources`

On a service, each folder from which a run may read a secret of type
file. See [Server values](server-values.md).

```toon
secret_sources[1]: /run/secrets
```

A folder may not be `/`, a file system of the kernel, `/etc`, `/home`,
`/root`, `/var`, `/run` or the temp folder as a whole, a home folder, or a
folder of Tumult. The rules for each layout are in
[Variables and secrets](../guides/variables-and-secrets.md#on-the-daemon-and-mcp).

## `step_env`

A variable of the environment of Tumult that every step of every run gets,
with the value Tumult has. A step starts with a small environment, and
`HOME` is a folder of its run.

```toon
step_env[2]: DOCKER_HOST, KUBECONFIG
```

Never `PATH`, a variable of the loader, or a variable of Tumult and its
services: the file is refused with the line of such a name. Every step
gets the rights a listed variable gives.

## `step_path`

The folders, from `/`, of the `PATH` a step gets. The list takes the place
of the system path, so list the system folders too. A folder the group or
others may write is left out.

```toon
step_path[7]: /usr/lib/postgresql/16/bin, /usr/local/sbin, /usr/local/bin, /usr/sbin, /usr/bin, /sbin, /bin
```

Without the list a step gets
`/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin`.

## `install_in`

The environments in which a run installs the packages its bundled tools
lack, before its first step. Without the list a run installs nothing.

```toon
install_in[2]: test, staging-1
```

Each entry is the exact name of one environment, with no pattern. A name
that counts as production refuses the file with its line. The rules are in
[Install the programs of a tool](install-programs.md#in-a-run).

## `load_scripts`

On a service, each folder whose files a run may start as a k6 script.
The folder, each folder above it and the scripts are read-only to the user
of the service.

```toon
load_scripts[1]: /srv/tumult/k6
```

A run reads every file of the folder, puts them in a private copy and
starts k6 from there. So k6 runs the files the approval binds, whatever
changes in the folder later.

| Rule | Why |
|---|---|
| At most 2000 files and 64 MiB in the folder | Each run copies all of it |
| `import`, `require` and `open` name a file of the folder, written as a text | A path outside it, or one made from a value, is not copied and not known |
| A link in the folder leads to a place in it | The same |
| A module from an `https` address is allowed | k6 loads it itself, and no approval binds it |

A folder that breaks a rule refuses the run before its first step. The check
helps to find mistakes and is no wall: an admin who writes to the folder can
still hide what a script opens.

On the CLI a k6 script is a file in the working folder of the run or in
the folder for files.

## A complete file for a small daemon

A daemon that checks an orders service, its database, one Kubernetes
namespace and one cloud function, with one plugin of its own and one old
self test. Each line was written by the command of its list, or by hand for
`allow_steps` here:

```toon
http_hosts[2]: "orders.internal:8080", "*.svc.internal:443"
targets[4]: "orders-db:5432", "orders-*", "10.20.0.0/16", "namespace:shop"
cloud[1]: "aws/ec2_stop_instance"
env_names[1]: CHAOS_DB_PASSWORD
secret_sources[1]: /run/secrets/tumult
step_env[1]: DOCKER_HOST
load_scripts[1]: /srv/tumult/k6
allow_plugins[1]{folder,tree_sha256,added_by,reason}:
  /srv/tumult/plugins/acme-spool,966948b68c4474645ab0a5d02dcef6768efec6a4ae0b8b501b78fe6a0b5f6f59,ops-admin,acme mailer spool checks
allow_steps[1]:
  - program: /usr/local/bin/orders-selftest
    arguments[1]: "--quick"
    expires: "2027-03-31"
    added_by: ops-admin
    reason: orders team self test until it is a plugin
```

| Line | Lets a run on the daemon |
|---|---|
| `http_hosts` | Check `orders.internal` on port 8080, and any name under `svc.internal` on 443 |
| `targets` | Name the database on port 5432, the containers `orders-*`, the addresses of one subnet, and the namespace `shop` |
| `cloud` | Stop an EC2 instance the account of the daemon reaches |
| `env_names`, `secret_sources` | Read one variable and the files of one folder for its secrets |
| `step_env` | Give every step `DOCKER_HOST` |
| `load_scripts` | Start a k6 script of `/srv/tumult/k6` |
| `allow_plugins` | Run the plugin `acme-spool` while its files keep that digest |
| `allow_steps` | Run one exact self test until the end of March 2027 |

## The shipped files

| File | Used by | What it lists |
|---|---|---|
| `docker/policies/demo.toon` | The daemon and the MCP server of the demo, through `TUMULT_TOOL_POLICY` | The hosts and targets the demo steps call, `DOCKER_HOST` for the steps, the password of `demo-postgres` from a variable, the k6 folder of the examples, the marked functions of the demo (rehearsal, proxies, timewarp, one CPU load, and the backup, drop and restore of `orders`), and the four SSH commands of `demo-ssh.toon` on the throwaway host `demo-sshd` |
| `docker/policies/labs.toon` | The labs image, as its system file | The hosts the lessons call, the two lab Postgres servers, `PGPASSWORD` for the steps, the PostgreSQL 16 client on the path, and the backup, drop and restore of `orders` |
| `docker/policies/kronika.toon` | The daemon of the Krönika stack, through `TUMULT_TOOL_POLICY` | Only the rehearsal functions that the Krönika experiments start |

`docker/policies/demo.toon`:

```toon
http_hosts[3]: "demo-app:8080", "demo-app:9999", "127.0.0.1:18080"
targets[4]: "127.0.0.1:18080", demo-app, demo-postgres, demo-postgres-standby
load_scripts[1]: /demo/examples/k6
service_functions[14]: tumult-db-postgres/backup, "tumult-db-postgres/drop-database:orders", "tumult-db-postgres/restore:orders", tumult-net/inject_latency, tumult-net/stop_proxy, tumult-rehearsal/burn-cpu, tumult-rehearsal/fill, tumult-rehearsal/freeze-worker, tumult-rehearsal/kill-worker, tumult-rehearsal/make-files, tumult-rehearsal/start-worker, tumult-stress/cpu-stress, tumult-timewarp/rng-pressure, tumult-timewarp/token-ttl
step_env[1]: DOCKER_HOST
env_names[1]: DEMO_POSTGRES_PASSWORD
allow_remote[4]{host,user,port,command,key_file,accept_any_host_key}:
  demo-sshd,tumult,22,echo alive,/demo/ssh-key/id_ed25519,true
  demo-sshd,tumult,22,uname -a,/demo/ssh-key/id_ed25519,true
  demo-sshd,tumult,22,"pkill -x stress-ng || true",/demo/ssh-key/id_ed25519,true
  demo-sshd,tumult,22,"stress-ng --cpu 1 --timeout 3s --metrics-brief",/demo/ssh-key/id_ed25519,true
```

`docker/policies/labs.toon`:

```toon
http_hosts[5]: "chaos-target:5000", "dr-orders:8080", "lab-pg-primary:8008", "lab-pg-standby:8008", "shop:5000"
targets[2]: lab-pg-primary, lab-pg-standby
step_env[1]: PGPASSWORD
step_path[7]: /usr/lib/postgresql/16/bin, /usr/local/sbin, /usr/local/bin, /usr/sbin, /usr/bin, /sbin, /bin
service_functions[3]: tumult-db-postgres/backup, "tumult-db-postgres/drop-database:orders", "tumult-db-postgres/restore:orders"
```

`docker/policies/kronika.toon`:

```toon
service_functions[6]: tumult-rehearsal/burn-cpu, tumult-rehearsal/fill, tumult-rehearsal/freeze-worker, tumult-rehearsal/kill-worker, tumult-rehearsal/make-files, tumult-rehearsal/start-worker
```

The labs run `tumult` on the CLI, which needs no `service_functions` entry.
The list is there so the same lessons also run on a service.

## Next

- [What an experiment may run](what-an-experiment-may-run.md)
- [Set up a daemon after the upgrade](daemon-after-the-upgrade.md)
