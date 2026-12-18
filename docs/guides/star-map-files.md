---
title: Star Map from files
parent: Read the evidence
grand_parent: Guides
nav_order: 1.7
summary: "Put teams, functions, workloads and dependencies on the Star Map with org.yaml, manifests and a topology file"
---

# Star Map from files

Some parts of the [Star Map](star-map.md) come from files you keep: your
teams and functions in `org.yaml`, your Kubernetes manifests and a
topology file. Each edge they give has the source `declared`. This page
shows each file, what it adds and how to load it.

| File | Adds | Load it | Shows |
|---|---|---|---|
| `org.yaml`: `nodes`, `assignments` | org units, `owns` | Edit it, or `POST /api/org` | within 60 s; at once with the API |
| `org.yaml`: `functions` | entities with their tier, `implements`, `owns`, how often a DR test is due | Edit it, or `POST /api/org` | within 90 s |
| Kubernetes manifests | workloads, `runs_on`, declared systems and entities | Files in `KRONIKA_MANIFESTS_DIR` | within 30 s |
| Topology file | `depends_on` | `POST /api/topology`, or `tumult topology import` with tumultd stopped | at once with the API |
| Coverage gaps | gap nodes | `tumult chaosgraph coverage-gaps --refresh`, tumultd stopped | when tumultd is back |

## The org file

The file is `KRONIKA_ORG_FILE`, or `org.yaml` next to the lake file. The
map reads three parts of it:

| Part | On the map |
|---|---|
| `nodes` | org units, `org:<path>` |
| `assignments` | `owns`: the unit that owns an entity |
| `functions` | the register: see [Functions](#functions) |

```yaml
nodes:
  - {name: platform, kind: domain}
  - {name: data, kind: unit, parent: platform}
  - {name: data-team, kind: team, parent: data}
assignments:
  - team: data-team
    targets: ["message-queue*", "config corruption*"]   # experiment names
    entities: ["cif-0002", "cif-0004"]                   # ict.entity.id values
```

The owner of an entity is the first of these that names one:

1. `ict.entity.owner` on telemetry;
2. the `assignments` of `org.yaml`;
3. the `org_unit` of the function in the register;
4. the owner of its experiments.

### Check a file and load it at once

Check a file before you put it in place. `tumult org check` reads it with
the two parsers of the daemon, the org tree and the function register. It
opens no lake, so it works next to a running daemon.

```text
$ tumult org check demo/kronika/org.yaml
demo/kronika/org.yaml is valid: 9 units, 4 assignments, 6 functions
```

A file with an error exits `1` with the reason, such as
`function 'cif-0042': org unit 'platform/x' is not in the hierarchy`.
A warning goes to stderr, and the file is still valid. The
[DORA score](dora-score.md#fields-for-the-register-of-information) lists
the fields the register of information checks.

Then put the file in place. The daemon reads it again every minute
(`KRONIKA_REGISTER_RELOAD_INTERVAL`; `off` reads it at start only), so no
restart is needed. Or skip the wait: an admin sends the file to the
daemon.

```bash
curl -X POST --data-binary @org.yaml \
  -H "Authorization: Bearer $TUMULT_DAEMON_TOKEN" \
  "$TUMULT_DAEMON_URL/api/org"
```

| Answer | When | What changes |
|---|---|---|
| `200` | The file is valid and the org file can be written | The org file, at once. The answer has the counts and the `warnings`. The functions reach the lake at the next reload |
| `400` | The file is not valid. The answer has the reason | Nothing |
| `403` | The caller is not an admin, or is an admin with environment scopes | Nothing |
| `409` | The org file is read-only, as in the demo, or is not there | Nothing |

A file with an error is refused as a whole, and the log says
`org file refused` with the reason. The units, owners and functions of
the last valid file stay in force. When there is none, as at start, the
units of the refused file are used if they are valid on their own, else
the tree is empty.

<!-- Screenshot to come: docs/images/3.1.2/screenshots/terminal-org-check.png, tumult org check demo/kronika/org.yaml and its one line of output. -->

### Functions

The `functions` of the same file are the register of the
[DORA score](dora-score.md#declare-your-functions). Each active function
is an entity on the map with its tier, also when it sends no telemetry. It
shows as declared, and as a gap when nothing tests it. A function needs
its legal entity in `legal_entities`, and its `org_unit` must be a path of
the `nodes`.

| Key | Example | On the map |
|---|---|---|
| `id`, `tier` | `cif-0002`, `important` | the entity `ent:cif-0002` with its tier |
| `services` | `["message-queue*", "config-service*"]` | `implements` from each service that a pattern matches: a service of the spans or of the topology file. A name with no `*` is a declared service when it sends no spans |
| `org_unit` | `platform/data` | `owns`, after telemetry and the assignments |
| `test_plan` | `[{kind: dr, interval_days: 90}]` | how often the systems of `services` need a DR test. A late test is a risk |
| `retired: true` | | none: the function leaves the map and the score, and keeps its id in the register |

A worked example from the demo: the function `cif-0002` (Messaging) in
`demo/kronika/org.yaml` gives these edges, all `declared`:

| Edge | Why |
|---|---|
| `org:platform/data/data-team\|owns\|ent:cif-0002` | The assignment of `data-team` names `cif-0002`. It wins over the `org_unit` `platform/data` |
| `svc:message-queue\|implements\|ent:cif-0002` | `message-queue*` matches a service of the demo topology |
| `svc:config-service\|implements\|ent:cif-0002` | `config-service*` matches a service of the demo topology |

The demo leaves `cif-0005` (session-cache) out of every assignment, so the
map shows it under the unassigned unit.

## Workloads

Put the manifests under `KRONIKA_MANIFESTS_DIR`. Each build reads every
`.yaml` and `.yml` file there: a Deployment, StatefulSet or DaemonSet is a
workload, `wl:<namespace>/<kind>/<name>`. Its labels name its system,
environment and entity. From `demo/kronika/manifests/workloads.yaml`:

```yaml
apiVersion: apps/v1
kind: Deployment
metadata:
  name: api-worker
  namespace: demo
  labels:
    app: api-worker
    resilience.target.system: api-worker
    resilience.target.component: api
    resilience.target.environment: demo
    ict.entity.id: cif-0001
```

| Label | Gives |
|---|---|
| `resilience.target.system`, `resilience.target.environment` | the system `sys:demo/api-worker` |
| `resilience.target.component` | the component `cmp:demo/api-worker/api` |
| `app`, or `app.kubernetes.io/name` | `runs_on` from `svc:api-worker` to `wl:demo/deployment/api-worker`, when that service is on the map. Else `runs_on` comes from the component, else from the system |
| `ict.entity.id` | `ent:cif-0001`, which the system, the component and the service implement |

A service whose spans name the namespace and the deployment
(`k8s.namespace.name`, `k8s.deployment.name`) runs on the workload too,
with the source `telemetry`.

A node that only a manifest names says in its drawer: "Known from a
declaration only; not seen in telemetry."

![The drawer of a system that only a manifest names](../images/3.0/screenshots/starmap-data-declared.png)

## Topology and coverage gaps

A topology file declares which service depends on which. It gives the
`depends_on` edges. Every system a demo experiment tests is a service in
`demo/kronika/topology.toml`:

```toml
[[service]]
name = "checkout"
depends_on = ["api-worker", "session-cache"]
tier = "service"
owner = "runtime-team"
```

While tumultd runs, an admin sends the file to the daemon. It checks the
file as the command does and replaces the whole declared topology. The
answer has the counts of `services` and `dependencies`. A file with an
error is `400` with the reason, and nothing changes. The caller needs the
Admin role and no environment scopes.

```bash
curl -X POST --data-binary @topology.toml \
  -H "Authorization: Bearer $TUMULT_DAEMON_TOKEN" \
  "$TUMULT_DAEMON_URL/api/topology"
```

Two commands write the lake file themselves, not through tumultd. A lake
has one writer: while tumultd runs, both stop at once with an error that
says the lake is in use. Stop tumultd first, then start it again:

```sh
tumult topology import topology.toml
tumult chaosgraph coverage-gaps --refresh
```

Both write `TUMULT_LAKE_PATH`, or `~/.tumult/lake.duckdb`. Add `--store`
when tumultd keeps its lake somewhere else. The keys of a topology file
are on [ChaosGraph and topology](chaosgraph.md#declare-your-topology).

### Suggest a topology

To start a topology file from what the spans show, ask for a suggestion.
It keeps the declared topology and adds each call between services that it
does not declare, with a comment that counts the calls:

```sh
tumult topology suggest --output suggested.toml   # asks the daemon at TUMULT_DAEMON_URL
```

Read the file, keep what is true, then import it as above. Until then the
map shows none of it: nothing suggested is on the map. Calls to external
peers are left out, since an import would make each one a service. More
in [ChaosGraph and topology](chaosgraph.md#suggest-it-from-the-calls).

## Next

- [Star Map from runs and records](star-map-evidence.md): the evidence on
  the map.
- [Star Map from telemetry](star-map-telemetry.md): services, peers,
  workloads and hosts from spans and entity events.
- [DORA score](dora-score.md): the function register in `org.yaml`.
