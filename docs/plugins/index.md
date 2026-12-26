---
title: Plugins
nav_order: 4
has_children: true
# The tables below list the plugins, so no list of child pages.
has_toc: false
---

# Plugins

A plugin gives Tumult faults to inject and probes to read. Tumult ships
20 plugins. This page lists them and shows how a step calls one.

```mermaid
flowchart TD
    accTitle: How a step reaches a plugin
    accDescr: A step names a plugin and a function. A script plugin runs as a shell script that reads TUMULT variables. A native plugin is Rust code inside the tumult binary. Both act on your system, and their output goes into the journal.
    step[A step in the experiment] -->|type: script| script[Shell script of the plugin]
    step -->|type: native| native[Rust code in tumult]
    script --> system[Your system]
    native --> system
    script -.->|output| journal[Journal]
    native -.->|output| journal
```

## Two kinds of plugin

| | Script plugin | Native plugin |
|---|---|---|
| What it is | A folder with `plugin.toon` and shell scripts | Rust code built into `tumult` |
| Provider type | `script` | `native` |
| Arguments reach it as | Environment variables `TUMULT_<NAME>` | JSON values |
| Runs on | Linux and macOS (`/bin/sh`) | Every system that runs `tumult` |
| Write your own | Yes, no Rust needed | Only by changing Tumult |

A step runs on the machine that runs Tumult. To act on another host, use
[tumult-ssh](tumult-ssh.md).

## Call a script plugin

```toon
method[1]:
  - name: pause-the-database
    activity_type: action
    provider:
      type: script
      plugin: tumult-containers
      function: pause-container
      arguments:
        container_id: orders-db
      timeout_s: 30.0
```

Each argument reaches the script as an environment variable:
`container_id` becomes `TUMULT_CONTAINER_ID`. Numbers and `true` or
`false` arrive as text. Each count, time, size and rate of a bundled
plugin has a lowest and a highest value, and a percentage runs from 0 to
100. A value outside them is refused before the run. `timeout_s` ends a
script that runs too long: 300 seconds when the step gives none, and at
most 3600 seconds. A
native step names `plugin`, `function` and `arguments` the same way, with
`type: native`; its arguments stay JSON values.

A native function checks the type of each argument it reads. Write a
number without quotes, `replicas: 3` and not `replicas: "3"`. A `${...}`
placeholder always gives text, so it cannot fill a number argument of a
native step. A value of the wrong type, or a number out of range, stops the
step with an error that names the argument, the type it wants and the value
it got:

```text
argument `replicas`: expected a whole number from -2147483648 to 2147483647, got the text "3"
```

## What only the operator names

A few values name a program, a command or an image that a plugin starts. An
experiment cannot set them. The operator sets them in the environment of
Tumult: the shell of `tumult run`, or the service of the daemon or the MCP
server.

| Variable | What it names | Default |
|---|---|---|
| `TUMULT_K6_BINARY` | The k6 of the `load` section | `k6` |
| `TUMULT_PUMBA_IMAGE`, `TUMULT_STRESS_IMAGE` | The images of [tumult-pumba](tumult-pumba.md#images) | Pinned by digest |
| `TUMULT_K8S_NETEM_IMAGE`, `TUMULT_K8S_STRESS_IMAGE` | The images of [tumult-kubernetes](tumult-kubernetes.md#images) | See there |

A step that gives one of them as an argument is refused before the run:

```text
argument `pumba_image`: only the operator names what this plugin starts. Remove it from the experiment, and set TUMULT_PUMBA_IMAGE in the environment of Tumult
```

## Targets a service may reach

Some arguments name a target: a host, an address, a container, a
Kubernetes namespace or a URL. Each manifest says which kind. On the
daemon and MCP, the caller does not own the host, so such an argument must
match an entry of `targets` in the tool policy. A URL must match
`http_hosts`, as an HTTP step does. Tumult judges the filled value before
the run, and again when the step starts.

| Kind | An example value | The entries that hold it |
|---|---|---|
| `host` | `demo-postgres` | `demo-postgres` (every port), `demo-postgres:5432`, or a range for an address |
| `host_port` | `demo-kafka:9092`, or several with commas | `demo-kafka:9092`, `demo-kafka` (every port) |
| `address` | `10.0.0.7` | `10.0.0.7`, `10.0.0.0/8` |
| `address_list` | `10.0.0.7,10.0.0.8` | Every address must be held |
| `container` | `demo-redis` | `demo-redis`, `demo-*` |
| `namespace` | `shop` (Kubernetes) | `namespace:shop`, exactly |
| `url` | `http://demo-app:8080/` | An entry of `http_hosts` |

```toon
targets[5]: demo-postgres, demo-redis, "demo-kafka:9092", "demo-*", "namespace:shop"
http_hosts[1]: "demo-app:8080"
```

An admin adds one entry with `tumult tools allow-target <target>`. A step
whose target is not listed is refused, and the refusal names the
argument, not its value:

```text
step 'kill-idle-connections' names a target in pg_host that is not listed. This server reaches only the targets that an admin listed. Ask an admin, who can list it with: tumult tools allow-target <target>
```

### Defaults, ports and containers

An argument the step does not give is judged by its default, such as
`localhost`. The manifest states the default of each target argument, and
a test checks it against the script.

A host that takes its port in another argument, such as `pg_host` and
`pg_port`, is judged at that port: the port argument says `port_of:
pg_host`. An entry without a port holds every port of the host. An entry
with a port holds that port only.

| Step | `demo-postgres` | `demo-postgres:5432` |
|---|---|---|
| `pg_host: demo-postgres` (port 5432 by default) | Cleared | Cleared |
| `pg_host: demo-postgres`, `pg_port: 6000` | Cleared | Refused |

A function whose manifest says `reached_from: container` for an argument
connects from inside the container the step names. Then the container is
judged, and the argument needs no entry. It must still be in a plain form
and name no link-local or metadata address. Its loopback is the container
itself, so `localhost` passes there.

An optional target with no default says what a step without it reaches,
with `absent`. `absent: nothing` reaches no other target. `absent: all`
reaches every address, such as `add-latency` without `target_ip` on the
whole interface. Such a function acts on the host of the service, so its
manifest marks it: on a service it runs only under its `service_functions`
entry. The plain entry allows a step with the target, which needs its
`targets` entry too. A step without the target needs the entry
`<plugin>/<function>:every-address`:

```toon
service_functions[1]: tumult-network/add-latency
targets[1]: "10.20.0.0/16"
```

```toon
service_functions[1]: "tumult-network/add-latency:every-address"
```

Three functions have such a target: `add-latency` and `block-dns` of
`tumult-network`, and `network_blackhole` of `tumult-windows`.
`tumult tools allow-function` writes the entry, with `--for every-address`
for the wider one; see
[Production deployment](../guides/production-deployment.md).

`absent: all` and `entry_names` are for the bundled functions only. The
loader refuses a plugin of an admin folder that uses one, and so does
`python3 scripts/check-plugin-scripts.py --operator <plugin folder>`. In your own plugin,
mark the function `on_a_service: listed` and take the value as a checked
argument. `tumult tools allow-function <plugin>/<function>` then writes
its plain entry, for a plugin in an `allow_plugins` folder of the file too.

### Names of arguments

The names of the arguments of a step are exact, on every seat. A step
that gives one name twice in two cases, such as `host` and `HOST`, or a
declared name in another case, is refused before the run.

### What an entry holds

| Entry or value | Taken | Why |
|---|---|---|
| `10.0.0.7`, `demo-redis`, `fd00::7` | Yes | A plain form: four decimal numbers, an IPv6 address, a name whose last label has a letter |
| `2130706433`, `0x7f.1`, `127.1`, `010.0.0.1` | No | A number in another form; refused before any program runs |
| `::ffff:10.0.0.7` | As `10.0.0.7` | An IPv4 address mapped into IPv6 is judged as itself |
| `[fd00::7]:9092` | Yes | In a `host_port` an IPv6 address is in brackets with a port |
| `fd00::7:9092`, `demo:+80`, `demo:080` | No | A port is 1 to 65535, with no sign and no leading zero |
| `10.0.0.0/8`, `fd00:ab::/32` | Yes | The shortest range is `/8` (IPv6: `/32`), so `fd00::/8` is listed as its `/32` parts |
| `0.0.0.0/0`, `fd00::/16` | No | Too wide; refused with the line of the entry |
| `127.0.0.0/8`, `::1/128` | Warned | A range never holds a loopback, link-local, metadata or unspecified address |
| `localhost:5432`, `[::1]:6379` | Yes | An entry of this machine names one port |
| `localhost`, `127.0.0.1`, `host.docker.internal` | No | Without a port it would open every local service. In `http_hosts` the same holds for a daemon or MCP server, also for a wildcard such as `*.dev.localhost`; the CLI takes such an entry |
| `demo-*` | Containers | A `prefix*` entry holds container names only |

These names mean this machine as `localhost` does, and need a port too:

| Names of this machine |
|---|
| `ip6-localhost`, `ip6-loopback`, `localhost.localdomain` |
| `host.docker.internal`, `host.containers.internal` |
| `gateway.docker.internal`, `kubernetes.docker.internal` |

The script gets each host in the plain form the judge read: a name in
lower case, `::ffff:10.0.0.7` as `10.0.0.7`. Tumult does not resolve
names. A name that resolves to a metadata address is not caught on the
CLI. On a service the address rules hold for every target. An argument
used inside a listed container is judged by the container and the address
rules, not by the list. Two functions then connect out of the container:

| Function | Argument it reaches from the container |
|---|---|
| `create-topic`, `broker-count`, `topic-exists` and `wait-topic` of `tumult-kafka` | `kafka_bootstrap` |
| The Pumba ping | `ping_host` |

On the CLI you own the host, so any target may be named. A link-local or
cloud metadata address, such as `169.254.169.254`, is refused on both,
unless an entry names that exact address.

### Kubernetes

On a service, a step of `tumult-kubernetes` reaches the cluster and the
context of the service itself, not one of the caller. Its namespace must be
listed as `namespace:<name>`. There is no wildcard, so `kube-system`,
`kube-public` and `kube-node-lease` pass only by their exact entry. A call
with no namespace, which reaches every namespace, is refused on a service.
The functions of a node (`cordon_node`, `uncordon_node`, `drain_node`,
`node_status`) name no namespace. A network policy of
`apply_network_policy` names no namespace of its own, or the one of its
step, on every seat. The CLI is unchanged otherwise.

### Cloud functions

A step of `tumult-cloud` reaches the cloud account of the service. On a
service each function runs only when the `cloud` list of the policy names
it as `<provider>/<function>`, exactly. A function that destroys needs a
`!` at the end. A function that starts a stored template or experiment
names the one it may start, one per entry. An admin adds one with
`tumult tools allow-cloud <provider>/<function>`.

An entry allows the calls of its own function only. Each id a step gives,
and the AWS region, must be in the form its provider gives it, or the
step is refused before the run, on every seat. See
[the forms of the ids](tumult-cloud.md#the-forms-of-the-ids).

```toon
cloud[3]: "aws/ec2_stop_instance", "aws/ec2_terminate_instance!", "aws/fis_start_experiment:EXT1a2b3c4d"
```

| Entry | What the function can do with the account of the service |
|---|---|
| `aws/fis_start_experiment:<template id>` | Start that one FIS experiment template: the template decides what it stops or deletes |
| `aws/fis_stop_experiment` | Stop FIS experiments |
| `aws/fis_experiment_status` | Read the status of FIS experiments |
| `aws/ec2_stop_instance` | Stop any EC2 instance the account of the service reaches |
| `aws/ec2_terminate_instance!` | Terminate any EC2 instance the account can terminate. It does not come back. |
| `azure/chaos_start:<subscription>/<resource group>/<experiment>` | Start that one Chaos Studio experiment: the experiment decides its faults |
| `azure/chaos_cancel` | Cancel Chaos Studio experiments |
| `azure/chaos_status` | Read the state of Chaos Studio experiments |
| `gcp/compute_stop_instance` | Stop any Compute Engine instance the account of the service reaches |

## Files of a step

Some arguments name a file or a folder that a step writes, reads or
removes. It stays inside one folder, `~/.tumult/files`. The operator sets
another one in `TUMULT_FILES_DIR`.

| Plugin | Arguments |
|---|---|
| `tumult-db-postgres` | `backup_path`, `ledger_path` |
| `tumult-loadtest` | `k6_out`, `k6_results` |

A plain name such as `orders.dump` starts in that folder. A full path must
lead into it. Any other path is refused before the run, also when a link
leads outside. In a container, name a folder on a volume when a file must
outlive the container.

On a service, all runs share this folder for now, whatever the environment
of the run.

## Where Tumult finds script plugins

The bundled script plugins are in the binary. A plugin of your own runs
only when an admin allows its folder in the tool policy:

```bash
tumult tools allow-plugin /srv/tumult/plugins/acme-queue
```

The entry holds the folder and the digest of its files. A run refuses
the plugin when a file changed, and says the command that allows the new
files. When a plugin has the name of a bundled plugin, the bundled plugin
runs. Tumult reads no other folder: not `./plugins/`, not
`~/.tumult/plugins/`, and not `TUMULT_PLUGIN_PATH`. Each run copies the
plugins it uses to a private folder and runs the steps from that copy.

The copy keeps the checked files from change during the run. It is not a
sandbox: a plugin script can read any file its user can read.

Some rules for a folder of your own:

- Only you (or root) may change it. `allow-plugin` and each run refuse a
  folder, a file in it or a folder above it that the group or others may
  write, or that another user owns. With the umask 002 of many systems,
  new files are group-writable. Fix a folder with:
  `chmod -R go-w <folder>`.
- It holds everything its scripts load, such as its own `lib` folder. The
  shared `lib` of the bundled plugins is not there.
- Give it a name of its own. A plugin with the name of a plugin of Tumult
  is refused, by `allow-plugin` and by each run.
- When two allowed folders hold a plugin of the same name, the first in
  the tool policy runs and a warning names the other.
- The daemon and MCP name a plugin of your own by its name and digest to
  their callers. The folder is in the log of the service only.
- A plugin that lists an interpreter, such as `sh` or `python3`, in its
  `programs` can run any code with it. Allow it only when you trust it in
  full.

Native plugins are always there. `tumult discover` lists both kinds:

```bash
tumult discover
tumult discover --plugin tumult-network
```

The Author page of Krönika shows the script plugins as a catalog, with a
form for each action:

![The Author page lists the actions and probes of each script plugin](../images/3.0/screenshots/author.png)

## Bundled plugins

### Native (8)

| Plugin | What it does |
|---|---|
| [tumult-ssh](tumult-ssh.md) | Runs a command on a remote host over SSH |
| [tumult-kubernetes](tumult-kubernetes.md) | Deletes pods, scales deployments, drains nodes, adds latency or stress inside a pod |
| [tumult-windows](tumult-windows.md) | Kills a process, loads the CPU or blocks traffic on a Windows host |
| [tumult-net](tumult-net.md) | A TCP proxy that adds latency, limits bandwidth, splits, corrupts or cuts connections |
| [tumult-cloud](tumult-cloud.md) | Starts and stops AWS FIS and Azure Chaos Studio experiments, stops EC2 and GCP instances |
| [tumult-http](tumult-http.md) | Checks a URL, sends a control call, waits until a URL passes, times a few requests |
| [tumult-hold](tumult-http.md#tumult-hold) | Waits a number of seconds, and stops at once when the run is stopped; `noop` gives back a fixed text |
| [tumult-agentic](tumult-agentic.md) | Runs the bundled agentic smoke and trajectory packs as steps |

### Script (12)

| Plugin | What it does |
|---|---|
| [tumult-containers](tumult-containers.md) | Kills, stops, pauses or limits a Docker or Podman container |
| [tumult-db](tumult-db.md) | Three plugins: `tumult-db-postgres`, `tumult-db-mysql`, `tumult-db-redis` |
| [tumult-kafka](tumult-kafka.md) | Kills or cuts off a broker; reads lag, brokers and replicas |
| [tumult-loadtest](tumult-loadtest.md) | Starts and stops k6, reads its numbers |
| [tumult-network](tumult-network.md) | Latency, packet loss, DNS faults and partitions on the host |
| [tumult-process](tumult-process.md) | Kills, suspends or resumes a process |
| [tumult-pumba](tumult-pumba.md) | Network faults, kills and stress for one container, through Pumba |
| [tumult-rehearsal](tumult-rehearsal.md) | Rehearses a fault on files and a stand-in worker in the folder of the run |
| [tumult-stress](tumult-stress.md) | CPU, memory and disk load with `stress-ng` |
| [tumult-timewarp](tumult-timewarp.md) | Clock skew, certificate and token expiry, load on the random number generator |

## Programs in the tumult image

Each tool names, in its manifest, the programs it starts. The `tumult`
image, and the `tumult-mcp` image built on it, hold a Debian package for
each of them. The table is kept in `docker/image-programs.toml`, and a
test checks the image against it. The package `tumult` is a binary of
Tumult itself.

| Package | Programs |
|---|---|
| `bind9-dnsutils` | `dig`, `nslookup` |
| `bind9-host` | `host` |
| `coreutils` | `cat`, `cp`, `cut`, `date`, `dd`, `df`, `dirname`, `du`, `head`, `mkdir`, `mktemp`, `mv`, `rm`, `rmdir`, `sha256sum`, `sleep`, `tail`, `timeout`, `touch`, `tr`, `uname`, `wc` |
| `dash` | `sh` |
| `default-mysql-client` | `mysql` |
| `docker-cli` | `docker` |
| `findutils` | `find` |
| `grep` | `grep` |
| `iproute2` | `ip`, `tc` |
| `iptables` | `iptables` |
| `iputils-ping` | `ping` |
| `libc-bin` | `getent` |
| `mawk` | `awk` |
| `openssl` | `openssl` |
| `postgresql-client-16` | `pg_dump`, `pg_isready`, `pg_restore`, `psql` |
| `procps` | `pgrep`, `ps`, `sysctl`, `top` |
| `redis-tools` | `redis-cli` |
| `sed` | `sed` |
| `stress-ng` | `stress-ng` |
| `tumult` | `tumult-net-proxyd` |
| `util-linux` | `flock`, `setsid` |

The image does not hold these programs:

| Program | Why |
|---|---|
| `faketime` | Optional. A clock step with a target container runs faketime in that container. |
| `iostat` | Optional. macOS only. |
| `k6` | Not in Debian. Give the image a k6 binary, or run k6 steps on a host that has k6. |
| `kafka-broker-api-versions` | Not in Debian. The probe uses docker when the Kafka tools are not there. |
| `kafka-broker-api-versions.sh` | Not in Debian. The probe uses docker when the Kafka tools are not there. |
| `kafka-consumer-groups` | Not in Debian. Run the consumer lag probe on a host that has the Kafka tools. |
| `kafka-consumer-groups.sh` | Not in Debian. Run the consumer lag probe on a host that has the Kafka tools. |
| `kafka-topics` | Not in Debian. Some topic steps use docker when the Kafka tools are not there. |
| `kafka-topics.sh` | Not in Debian. Some topic steps use docker when the Kafka tools are not there. |
| `oha` | Not in Debian. Give the image an oha binary, or run oha steps on a host that has oha. |
| `podman` | The image has docker, the other program of each such step. |
| `pumba` | Not in Debian. The Pumba steps run Pumba in a container with docker. |
| `python3` | Optional. Without it the k6 summary step counts the lines of the output. |
| `vm_stat` | Optional. macOS only. |

The image has no compiler and no package lists. It runs as a user that
is not root, so nothing can be installed there. On a host,
[`tumult tools install`](../security/install-programs.md) gets the programs
of a tool.

### Which image runs which tools

Each image that holds Tumult runs the native tools. The table says which
plugins the stack of each image runs. The image holds the programs of
those plugins, but for the rows of the tables above, and the rows below.

| Image | Plugins it runs | Programs it does not hold |
|---|---|---|
| `tumult`, `tumult-mcp` | All | The table above |
| `tumultd` (Krönika) | `tumult-containers`, `tumult-db-postgres`, `tumult-rehearsal`, `tumult-stress`, `tumult-timewarp` | `k6`, `oha` |
| Labs | `tumult-db-postgres` | `docker`, `k6` |

The labs hold no Docker socket, and no lesson stops, starts or restarts a
database container.

## Next

- Write your own: [Write a plugin](authoring-guide.md)
- All the keys of a step: [Experiment format](../guides/experiment-format.md)
