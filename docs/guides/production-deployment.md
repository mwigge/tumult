---
title: Production deployment
parent: Operate
nav_order: 1
summary: "Deploy the daemon and the MCP server safely"
---

# Production deployment

Run `tumultd` (API, web UI, ingest, run queue) and the MCP server as secure
services. A plain `tumult run` on one machine needs none of this.

```mermaid
flowchart TD
  accTitle: A production deployment of Tumult
  accDescr: Browsers, CI and agents reach tumultd and the MCP server through TLS. The OTel Collector sends telemetry to tumultd with the ingest token. tumultd is the one writer of the DuckDB lake, which is backed up, and runs plugins against the systems under test.
  people["Browsers, CI, agents"] --> tls["TLS: a reverse proxy, or tumultd itself"]
  tls --> daemon["tumultd<br/>:4318 API, web UI, OTLP/HTTP<br/>:4317 OTLP/gRPC"]
  tls --> mcp["MCP server :3100"]
  collector["OTel Collector"] -->|"ingest token"| daemon
  daemon --> lake[("DuckDB lake<br/>one writer")]
  daemon --> plugins["Plugins"] --> targets["Systems under test"]
  lake --> backup[("Backup")]
```

## Secure it first

- **The daemon fails closed.** `tumultd` refuses to start on a non-loopback
  address when OTLP ingest has no `KRONIKA_INGEST_TOKEN`, or when the API has
  no user yet and no bootstrap admin password.
- **Encrypt the network.** Set `KRONIKA_TLS_CERT` and `KRONIKA_TLS_KEY` (PEM)
  and both listeners serve TLS; clients then use `https://`, see
  [Clients of a TLS daemon](#clients-of-a-tls-daemon). Set both or
  neither: one alone, a missing file or a bad pair stops the start. Or leave
  them unset, bind to `127.0.0.1` and end TLS at a proxy (gRPC needs HTTP/2).
- **Give the MCP server a daemon.** With `TUMULT_DAEMON_URL` it asks the daemon
  who each token names. It binds `127.0.0.1` by default and will not serve
  HTTP on another address without a daemon. Never expose
  `:3100` to the internet; put a TLS proxy in front, and name the hosts your
  clients use in [`TUMULT_MCP_ALLOWED_HOSTS`](mcp-guide.md#host-names).
- **Verify SSH host keys** with the default `verify` policy; `accept-any` is
  for throwaway labs only. See [tumult-ssh](../plugins/tumult-ssh.md).

### Clients of a TLS daemon

With TLS on, point the CLI and the exporters at `https://` URLs. They trust
the system store. A certificate from a private CA also needs the CA file
(PEM) of that CA:

```bash
export TUMULT_DAEMON_URL=https://tumultd.internal:4318
export TUMULT_DAEMON_CA_FILE=/etc/tumult/ca.pem
export OTEL_EXPORTER_OTLP_ENDPOINT=https://tumultd.internal:4317
export OTEL_EXPORTER_OTLP_CERTIFICATE=/etc/tumult/ca.pem
```

| Setting | What it is for |
|---|---|
| `TUMULT_DAEMON_CA_FILE` | The requests the CLI sends to the daemon: the journal of `run`, and `gate`, `perf`, `manual` and `topology suggest`. They trust this CA as well as the system store |
| `OTEL_EXPORTER_OTLP_CERTIFICATE` | The OpenTelemetry name, for the traces, metrics and logs of `tumult` and `tumult mcp`. As in other OpenTelemetry SDKs, the exporters then trust this file in place of the system store |
| The system store of the host | Add the CA there in place of both. When `SSL_CERT_FILE` or `SSL_CERT_DIR` is set, it is read in place of the system store |

The certificate must name the host of the URL. When a client refuses the
certificate, the error says why:

| Error | Cause |
|---|---|
| `UnknownIssuer` | A CA the client does not trust |
| `not valid for name` | A host the certificate does not name |
| `CaUsedAsEndEntity` | A server certificate marked as a CA, as `openssl req -x509` makes it by default. Make it again with `-addext basicConstraints=critical,CA:FALSE` |

`tumultd` sends its own telemetry to itself over loopback. It needs none
of this.

### Krönika behind a proxy

A proxy with TLS in front of the daemon needs no change. The daemon sends a
content security policy with each page. Do not let the proxy add a script to
a page: the browser refuses it. No other site can show Krönika in a frame.
To frame it on purpose, change one directive in the proxy:
[Behind a proxy](../security/what-a-browser-is-told.md#behind-a-proxy).

### MCP tokens and roles

Over HTTP, set `TUMULT_DAEMON_URL` and let each user give their agent a
[token for MCP](mcp-guide.md#tokens-for-agents). The daemon keeps the tokens;
the server keeps none.

Over HTTP the server does not start with a shared token, because such a token
does not say who calls. Take `TUMULT_MCP_TOKEN` and `TUMULT_MCP_AUTH_CONFIG`
out of its settings, and `~/.tumult/mcp-auth.toml` out of its home.

Over stdio a token is optional. The server reads a TOML file from
`--auth-config`, `TUMULT_MCP_AUTH_CONFIG` or `~/.tumult/mcp-auth.toml` (mode
`600`). Without a file, `TUMULT_MCP_TOKEN` is one token with the operator
role.

```toml
[[tokens]]                  # one block per token
token = "<viewer-secret>"   # openssl rand -hex 32
role  = "viewer"            # viewer, operator, approver or admin
```

An unknown token is refused. An unknown role, or a file that cannot be read,
stops the start with an error.

## Deploy

### Daemon on Kubernetes

`deploy/k8s/tumultd.yaml` runs one pod (`replicas: 1`, `Recreate`) as UID
`10001` with a `/data` volume. For a new, empty database, create the secrets
first (in Bash; the admin password needs 12 characters or more):

```bash
read -r -s -p "Initial admin password: " TUMULT_INITIAL_ADMIN_PASSWORD
printf '\n'
TUMULT_INITIAL_PROBE_TOKEN="kro_$(openssl rand -hex 32)"
kubectl create secret generic tumultd-secrets \
  --from-literal=ingest-token="$(openssl rand -hex 32)" \
  --from-literal=bootstrap-admin-password="$TUMULT_INITIAL_ADMIN_PASSWORD" \
  --from-literal=bootstrap-api-token="$TUMULT_INITIAL_PROBE_TOKEN"
kubectl create secret generic tumultd-probe-token \
  --from-literal=token="$TUMULT_INITIAL_PROBE_TOKEN"
unset TUMULT_INITIAL_ADMIN_PASSWORD TUMULT_INITIAL_PROBE_TOKEN
kubectl apply -f deploy/k8s/tumultd.yaml   # TUMULT_ENVIRONMENT in it: see below
kubectl rollout status deployment/tumultd
```

`TUMULT_ENVIRONMENT` says where the daemon runs. The file says `production`,
so another person than the one who asked approves each run. On a cluster for
tests, write its real name, such as `staging`. Has your production a name of
its own, such as `customer-a`? Add it to `TUMULT_PRODUCTION_ENVIRONMENTS`. See
[who may approve a run](../architecture/runs-and-approvals.md#who-may-approve-a-run).

The health probes send `TUMULTD_PROBE_TOKEN`, which starts as the token of
the bootstrap admin. Before you open the ingress:

1. Sign in as `admin` with the initial password. Krönika asks for a new
   password at once. The bootstrap token keeps working through this first
   change.
2. As an admin, create a Viewer user and change its password at its first
   sign in. Then mint its token: `POST /api/tokens` with its `user_id`. A
   later password change revokes the tokens the user had before.
3. Put that token in the `tumultd-probe-token` secret and run
   `kubectl rollout restart deployment/tumultd`.
4. When both probes pass, revoke the bootstrap token and remove
   `KRONIKA_BOOTSTRAP_ADMIN_PASSWORD` and `KRONIKA_BOOTSTRAP_TOKEN` from the
   manifest and the secret.

A database with users skips the bootstrap. With TLS on, probes need `https`.

### Daemon under systemd

`deploy/systemd/tumultd.service` binds loopback and keeps its state in
`/var/lib/tumult`. Install `tumultd` and `tumult-net-proxyd` in
`/usr/local/bin`. The archive has no metric definitions; copy them from the
source of the same release:

```bash
sudo install -d -m 0755 /var/lib/tumult/metrics
sudo install -m 0644 metrics/*.yaml /var/lib/tumult/metrics/
```

Put `KRONIKA_INGEST_TOKEN` in `/etc/tumult/tumultd.env`. The unit sets
`TUMULT_ENVIRONMENT=production`; on a test server, write its real name in the
same file. The bundled
plugins are in the binary. See [The tool policy file](../security/tool-policy-file.md)
and [Set up a daemon after the upgrade](../security/daemon-after-the-upgrade.md).
In the tool policy of the daemon, list each
plugin of your own and each folder of k6 scripts. Each SSH step of a run on
the daemon or the MCP server needs an entry for its host, its user and its
port, also for a bundled tool:

```bash
tumult tools allow-plugin <folder> --policy /etc/tumult/tools.toon
tumult tools allow-load-folder <folder> --policy /etc/tumult/tools.toon
tumult tools allow-step <experiment file> <step name> --policy /etc/tumult/tools.toon
```

Some bundled functions drop data on purpose, or act on the host of the
service. A run on the daemon or the MCP server starts one only when the
policy lists it under `service_functions`. The CLI needs no entry. These
are the marked functions. A test checks this table against the plugins.

| Function | Why it needs an entry |
|---|---|
| tumult-cloud/aws_ec2_terminate_instance | It ends an instance and its disks |
| tumult-db-postgres/backup | It writes a dump of any size on the service host |
| tumult-db-postgres/drop-database | It drops a database |
| tumult-db-postgres/exhaust-connections | It takes every connection of a server |
| tumult-db-postgres/restore | It writes a backup over a database |
| tumult-db-redis/flush-all | It deletes every key of a Redis server |
| tumult-db-redis/flush-db | It deletes every key of one test database of a Redis server |
| tumult-kafka/add-broker-latency | It stops, cuts off or slows a broker |
| tumult-kafka/kill-broker | It stops, cuts off or slows a broker |
| tumult-kafka/partition-broker | It stops, cuts off or slows a broker |
| tumult-kafka/partition-broker-rollback | It stops, cuts off or slows a broker |
| tumult-kubernetes/delete_network_policy | It deletes a network policy |
| tumult-kubernetes/delete_pod | It deletes a pod |
| tumult-loadtest/k6-start | It starts or stops k6 on the service |
| tumult-loadtest/k6-stop | It starts or stops k6 on the service |
| tumult-net/corrupt_bytes | It runs a proxy on a port of the service |
| tumult-net/fragment_stream | It runs a proxy on a port of the service |
| tumult-net/inject_latency | It runs a proxy on a port of the service |
| tumult-net/start_proxy | It runs a proxy on a port of the service |
| tumult-net/stop_proxy | It runs a proxy on a port of the service |
| tumult-net/terminate_connections | It runs a proxy on a port of the service |
| tumult-net/throttle_bandwidth | It runs a proxy on a port of the service |
| tumult-network/add-corruption | It changes the network or the name lookup of the service host |
| tumult-network/add-latency | It changes the network or the name lookup of the service host |
| tumult-network/add-packet-loss | It changes the network or the name lookup of the service host |
| tumult-network/block-dns | It changes the network or the name lookup of the service host |
| tumult-network/block-dns-rollback | It changes the network or the name lookup of the service host |
| tumult-network/delay-dns | It changes the network or the name lookup of the service host |
| tumult-network/partition-host | It changes the network or the name lookup of the service host |
| tumult-network/partition-host-rollback | It changes the network or the name lookup of the service host |
| tumult-network/redirect-dns | It changes the network or the name lookup of the service host |
| tumult-network/redirect-dns-rollback | It changes the network or the name lookup of the service host |
| tumult-network/reset-tc | It changes the network or the name lookup of the service host |
| tumult-process/kill-process | It signals a process of the service host |
| tumult-process/resume-process | It signals a process of the service host |
| tumult-process/suspend-process | It signals a process of the service host |
| tumult-rehearsal/burn-cpu | It keeps a CPU of the service busy |
| tumult-rehearsal/fill | It writes to the disk of the service |
| tumult-rehearsal/freeze-worker | It signals a process on the service |
| tumult-rehearsal/kill-worker | It signals a process on the service |
| tumult-rehearsal/make-files | It makes files on the disk of the service |
| tumult-rehearsal/start-worker | It starts a process on the service |
| tumult-stress/combined-stress | It loads the host of the service with stress-ng |
| tumult-stress/cpu-stress | It loads the host of the service with stress-ng |
| tumult-stress/io-stress | It loads the host of the service with stress-ng |
| tumult-stress/memory-stress | It loads the host of the service with stress-ng |
| tumult-timewarp/advance-clock-past-cert-expiry | It moves a clock of the service |
| tumult-timewarp/entropy-drain | It drains the entropy of the service host |
| tumult-timewarp/rng-pressure | It loads the random source of the service host |
| tumult-timewarp/skew-clock | It moves a clock of the service |
| tumult-timewarp/token-ttl | It moves a clock of the service |
| tumult-windows/cpu_stress | It acts on the machine Tumult runs on |
| tumult-windows/network_blackhole | It acts on the machine Tumult runs on |
| tumult-windows/network_blackhole_rollback | It acts on the machine Tumult runs on |
| tumult-windows/process_kill | It acts on the machine Tumult runs on |

List only the ones your experiments use:

```bash
tumult tools allow-function tumult-db-redis/flush-all --policy /etc/tumult/tools.toon
```

An entry says exactly what it allows:

| Entry | What it allows |
|---|---|
| `plugin/function` | Every step of the function. For a function that reaches every address without a target, only a step that names its target |
| `plugin/function:every-address` | Also a step of such a function that leaves out its target. These are `add-latency` and `block-dns` of `tumult-network`, and `network_blackhole` of `tumult-windows` |
| `tumult-db-postgres/drop-database:<database>` | A drop of this one database. The plain entry is refused |
| `tumult-db-postgres/restore:<database>` | A restore of this one database. The plain entry is refused |

The reader refuses an entry that can never match, and names the form that
works: a value on another function, `every-address` on another function, a
database that no step can give, such as `drop-database:Orders`, and the
same entry twice.

`--for` writes the wider forms:

```bash
tumult tools allow-function tumult-db-postgres/drop-database --for orders --policy /etc/tumult/tools.toon
tumult tools allow-function tumult-network/add-latency --for every-address --policy /etc/tumult/tools.toon
```

Up to 3.1.1 a service started these functions with no entry. When you
upgrade, a run that uses one is refused, and the error names the command
that adds it, in the form the step needs. It names the database of a
step in words, never its value. Add the ones your experiments and templates use before the
first run.

Create the first admin with `tumultd create-admin` while the service is stopped.

### Stop the daemon

Stop `tumultd` with SIGTERM or Ctrl+C. A run may have a fault to undo, so the
daemon waits until its runs end, and logs `daemon.stop.waits_for_runs` with
their ids. To end them now, send the signal once more: each run stops and rolls
back its fault, then the daemon ends.

systemd and Kubernetes kill a service that takes too long to stop. The next
start of the daemon then rolls back what was left. To give the runs more time,
raise `TimeoutStopSec` or `terminationGracePeriodSeconds`.

### MCP server

Deploy the daemon first. Both files point the server at it, and hold no
token of a caller: each user makes a
[token for MCP](mcp-guide.md#tokens-for-agents) and gives it to their agent.
The server has no token of its own. An agent
[asks for a run](mcp-guide.md#ask-for-a-run) as its user, the daemon starts it
on its host, and the tool policy of the daemon holds. Set
`TUMULT_MCP_KRONIKA_URL` to the address of Krönika in a browser, and an answer
links the page of the run.

- **systemd:** `deploy/systemd/tumult-mcp.service` runs `tumult mcp serve` on
  `127.0.0.1:3100`, beside `tumultd.service` on the same host.
- **Kubernetes:** `deploy/k8s/tumult-mcp.yaml` binds `0.0.0.0` for the
  Service, safe only because the daemon checks each token. It sets `TUMULT_DAEMON_INSECURE=1`,
  since the Service of the daemon is plain HTTP inside the cluster: remove it
  when the daemon has TLS. Its health check is `GET /health` on the port plus
  one.

Both give the server a [workspace](mcp-guide.md#the-workspace) apart from the
lake: `/var/lib/tumult-workspace`, and the claim `tumult-workspace` at
`/workspace`. Put your experiments there. Do the same in a deployment of your
own, with `TUMULT_MCP_WORKSPACE`. A folder of k6 scripts you list in the
workspace stays read-only to the server, and no tool writes in it:

```bash
TUMULT_MCP_WORKSPACE=/var/lib/tumult-workspace tumult mcp serve
chmod a-w /var/lib/tumult-workspace/k6 /var/lib/tumult-workspace/k6/*.js
```

Up to 3.1.1 the workspace was the folder the server started in: `/` in a
container, `/var/lib/tumult` with systemd and the folder of the lake on
Kubernetes. When you upgrade:

1. Copy your experiments and journals from the old folder to the workspace.
   The lake stays where it is.
2. Change the paths your clients send: a path outside the workspace is
   refused.
3. Give the caller of `tumult_topology_import` a token with the role `admin`.
   Over HTTP, give the agent a [token for MCP](mcp-guide.md#tokens-for-agents)
   of an admin user.
4. Set `TUMULT_DAEMON_URL`, and give each caller that asks for runs a token
   for MCP. The server does not start with a shared token. On Kubernetes,
   `tumult-mcp-token` is no longer read.
5. Give the daemon what the runs need: the programs, the network and the
   entries of its [tool policy](../security/tool-policy-file.md). No run starts
   on the host of a server over HTTP any more.
6. Set `TUMULT_MCP_ALLOWED_HOSTS` to the [host names](mcp-guide.md#host-names)
   your clients use. A request to any other name but localhost is refused.

### The images

Each image runs as a fixed user that is not root. The compose files of the
repository give each service a read-only root and name the paths it may
write. The files of the image belong to root, so a step can not change
them, and no step can install a program.

| Image | User | Writable in compose | Docker socket |
|---|---|---|---|
| `tumult` (the CLI) | `tumult`, 10001 | Its home (`/home/tumult`, the lake), `/workspace`, `/tmp` | Not mounted |
| `tumult-mcp` | `tumult`, 10001, of the `tumult` image | Its home, the journals or `/workspace`, `/tmp` | Not mounted: over HTTP it starts no step |
| `tumultd` | `kronika`, 10001 | `/data` (the lake, the files of a step), `/tmp` | Not mounted: in the demo stack it reaches Docker through [a proxy](#the-docker-proxy-of-the-demo) |

| Part | What to know |
|---|---|
| `/tmp` | A tmpfs: each run keeps the private copy of its plugins there. It may be mounted with `noexec`. A step then starts its programs through links to where they are installed. A program that is a script and looks for its files beside itself, such as the Kafka tools, needs a `/tmp` without `noexec`, or a `TMPDIR` on such a mount |
| The policy files in an image | Such as `/etc/tumult/policies/demo.toon`. They belong to root with mode 0644. The service reads them and can not change them, as the tool policy asks |
| The Docker socket | A service that holds it joins the group of the socket (`DOCKER_SOCKET_GID`; `make demo` sets it). Access to the socket is root on the host. Where a tool needs Docker, put a proxy before the socket, as the demo does, and never give either to the MCP server that agents talk to. List only the containers of your tests under [`targets`](../security/tool-policy-file.md): a step on any other container of that host is refused |
| A read-only root | Set `TUMULT_FILES_DIR` to a folder the daemon may write, such as `/data/files`. A backup or a ledger of a step goes there |
| `tumult-mcp-volumes` | A one-shot job that gives the volumes of `tumult-mcp` to its user at each start. A stack from before 3.1.2 wrote them as root |
| The policy file | An image has a named policy file or the system file, never both: Tumult does not start with both. Only the labs image has the system file |

[Which image runs which tools](../plugins/index.md#which-image-runs-which-tools)
lists the programs and plugins of each image.

### The Docker proxy of the demo

In the demo stack only `docker-proxy` mounts the Docker socket. `tumultd`
reaches it with `DOCKER_HOST`, on a network that the two share with no other
service. The proxy checks each call against a fixed list, and writes a new
one for Docker from the values it checked.

| Call | On | Passed |
|---|---|---|
| Read the state, pause, unpause, kill, stop, start, restart | `demo-app`, `demo-postgres`, `demo-postgres-standby` | Yes |
| Run `psql` or `pg_isready` in the container, with no extra rights | The two databases | Yes |
| Any call on another container | Every other container of the machine | No |
| Make, change or remove a container; build or pull an image; volumes, networks, swarm | Anything | No |

What it does not stop:

- A client of the proxy can stop or kill the three containers, and read
  their settings, with the demo password in them.
- `psql` can run a command inside its database container. It is not a wall
  around that container.
- It has no token. Any process in the `tumultd` container can call it, and so
  can a program on a Linux host that reaches the address of the container.
- It holds the socket itself, so a flaw in the proxy or in Docker is still a
  way to the host.

The tool policy still judges each step first. An experiment can not set
`DOCKER_HOST`: the policy file passes it to the steps under `step_env`. Pumba
makes containers of its own, so the daemon refuses a plan with a Pumba fault
before anyone approves it. Run those with the CLI on your machine.

| Health of this part | Where |
|---|---|
| Check | The health check of the container asks Docker through the socket. It also finds a wrong `DOCKER_SOCKET_GID` |
| SLI | The share of the calls it passed that Docker answered, from `docker_proxy_calls_total` |
| Default SLO | 99 % of them, since the proxy started |
| Row | `docker exec demo-docker-proxy python -B /proxy.py --status`. `make demo-check` fails when it is down or misses the SLO |

A refused call is one line in `docker logs demo-docker-proxy`. The proxy makes
24 calls at one time. One more gets a 503, and the health check still gets its
answer. A client that leaves gives its place back.

## Run one writer

One process writes the lake. The daemon holds its writer lock, so a CLI or
MCP command that writes stops with an error, and a command that only reads
works beside it. A shared volume does not make two writers safe. Run one
replica. With `TUMULT_DAEMON_URL` and `TUMULT_DAEMON_TOKEN` set, the CLI sends
its journal to the daemon. See [the lake and its upgrades](../operate/lake.md#one-writer-per-lake).
Backups: [Data portability](data-portability.md).

## Limit the impact of a run

- `max_concurrent_faults` is enforced: it caps the faults that run at once.
- `blast_radius` is a note for the journal and the audit. It enforces nothing.
- A guard probe halts the run and rolls back after `min_breaches` breaches in a row (default 1).

## Provider capabilities

| Runtime | What it includes |
|---|---|
| Release archives | `tumult`, or `tumultd`, each with the TCP helper `tumult-net-proxyd` and the bundled script plugins inside; install the programs the plugins start yourself |
| CLI and MCP image | the CLI, `tumult-mcp`, the script plugins, examples and GameDays, the TCP helper, the Docker CLI and an SSH client |
| Daemon image | `tumultd` with the web UI, the CLI, the script plugins, the metric definitions, the TCP helper, the Docker CLI, an SSH client, the PostgreSQL 16 client, `openssl` and `stress-ng` |
| MCP on Kubernetes | auth, a workspace and a temp directory; no target access and no Docker socket |

A listed plugin can still lack its tools (k6, oha, Docker), credentials or
network. Try a harmless probe in the real image, then a small fault with a
rollback on a disposable target.

## Before you go live

- [ ] One strong MCP token per user, viewer tokens for read-only use, a rotation plan
- [ ] TLS on `tumultd` or a TLS proxy, and clients that trust its CA; `KRONIKA_INGEST_TOKEN` set
- [ ] `OTEL_EXPORTER_OTLP_ENDPOINT` set; the lake volume persistent, encrypted, backed up
- [ ] [Execution bindings](execution-bindings.md) for the targets runs may touch
- [ ] Experiments set `max_concurrent_faults` and have guard probes
- [ ] Health, metrics and alerts: [Daemon settings and health](../operate/daemon-settings.md)
