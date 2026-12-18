---
title: Star Map from telemetry
parent: Read the evidence
grand_parent: Guides
nav_order: 1.6
summary: "How spans, client spans and entity events put services, peers, workloads and hosts on the Star Map"
---

# Star Map from telemetry

Your services send spans over OTLP, straight or through a Collector. Each
span puts its service on the [Star Map](star-map.md), with the system, the
function and the team it belongs to. This page shows which attribute makes
which node and edge. The other sources are on
[Star Map data](star-map-data.md).

![The Star Map: node kinds and how they link](../images/3.0/diagrams/erd-star-map.svg)

## Set the attributes once

Set the resource attributes at deploy time:

```sh
OTEL_SERVICE_NAME=message-queue
OTEL_RESOURCE_ATTRIBUTES="deployment.environment.name=prod,\
resilience.target.system=message-queue,\
resilience.target.component=broker,\
ict.entity.id=cif-0002,\
ict.entity.tier=critical,\
ict.entity.owner=data-team"
OTEL_EXPORTER_OTLP_ENDPOINT=http://tumultd.internal:4317
OTEL_EXPORTER_OTLP_HEADERS="authorization=Bearer <ingest-token>"
```

| Resource attribute | Node or edge | Id on the map |
|---|---|---|
| `service.name` | a service | `svc:<name>` |
| `resilience.target.system`, with `resilience.target.environment` or `deployment.environment.name` | a system | `sys:<env>/<system>` |
| `resilience.target.component` | a component of that system | `cmp:<env>/<system>/<component>` |
| `ict.entity.id`, `ict.entity.tier` | an entity, with `implements` from the service and the component, and to the system | `ent:<id in lower case>` |
| `ict.entity.owner` | `owns` from the org unit, by path or name | `org:<path>` |
| `k8s.namespace.name`, `k8s.deployment.name` | `runs_on` to the workload | `wl:<namespace>/deployment/<name>` |
| `host.id` | `runs_on` to the host, when entity events report that host | `host:<host.id>` |
| A span whose parent is in another service | `calls`, with the calls, errors and mean time | |

## A worked example: one service becomes five nodes

The service `checkout` sends one server span. Its resource says:

| Attribute | Value |
|---|---|
| `service.name` | `checkout` |
| `resilience.target.system` | `shop` |
| `resilience.target.environment` | `demo` |
| `resilience.target.component` | `api` |
| `ict.entity.id` | `CIF-0042` |
| `ict.entity.tier` | `critical` |
| `ict.entity.owner` | `db-team` |

The service `ledger` sends a span whose parent is that span of `checkout`.
The org file has the team `db-team` under the unit `data`. The map then
holds:

| Node | Kind | Parent | Why |
|---|---|---|---|
| `org:data/db-team` | org | `org:data` | The owner, found by name |
| `ent:cif-0042` | entity | `org:data/db-team` | Label `CIF-0042`, tier `critical`, flag `malformed_id` |
| `sys:demo/shop` | system | `ent:cif-0042` | `gap` is `missing`: nothing tested it |
| `cmp:demo/shop/api` | component | `sys:demo/shop` | |
| `svc:checkout` | service | `cmp:demo/shop/api` | |

| Edge | `source` |
|---|---|
| `org:data/db-team\|owns\|ent:cif-0042` | `telemetry` |
| `svc:checkout\|implements\|ent:cif-0042` | `telemetry` |
| `ent:cif-0042\|implements\|sys:demo/shop` | `telemetry` |
| `svc:checkout\|calls\|svc:ledger` | `observed`, `weight` 1, `errors` 0 |

- The node id of an entity is its id in lower case, so `CIF-0042` and
  `cif-0042` are one node. The label keeps the id as sent.
- `CIF-0042` gets the flag `malformed_id`: the agreed form is lower-case
  letters and digits in two or more parts joined by `-`, such as
  `cif-0042`, at most 63 characters.
- An edge id is `from|rel|to`, so it is the same in every answer.

<!-- Screenshot to come: docs/images/3.1.2/screenshots/starmap-spine-checkout.png, the Star Map focused on svc:checkout with depth 2: the team, the entity, the system, the component and the call to ledger. -->

When does it show? The daemon answers an export only after it stored the
spans. The map shows them within 30 seconds, when the kept map runs out.
A request with `Cache-Control: no-cache` gets a map at most 2 seconds old.
A service that sent no span in the range is not on the map, unless a
topology file or a function of the register names it.

![The Star Map with the tooltip of a CALLS edge: 1204 calls, 3 errors, source observed](../images/3.0/screenshots/starmap-data-edge.png)

## Calls to databases and other peers

A client span with no child span is a call to a peer that sends no spans
of its own: a database, a broker or a vendor API. Most instrumentation
libraries set these attributes for you:

| Span attribute | On the map |
|---|---|
| The first of `server.service.name`, `service.peer.name`, `peer.service`, `db.namespace` and `server.address` | an external peer, `ext:<name>`, with a `calls` edge from the service, source `observed`. An address is in lower case, with no port |
| `db.system.name` | the technology of the peer, such as `postgresql`. Never its name, so two databases stay two nodes |

For example, `checkout` sends a client span with `db.system.name=postgresql`,
`db.namespace=orders` and `server.address=DB.internal`. `db.namespace`
comes before `server.address`, so the peer is `ext:orders`, technology
`postgresql`.

- The client spans of the runner (`tumult`, and `tumult-mcp` in the demo)
  name no peer: they are probes of what Tumult tests.
- A map with more than 5,000 pairs of caller and peer says `truncated`.
- The status of each key, and the keys Tumult does not read, are in
  [Star Map mapping](../reference/star-map-mapping.md#ext-peers).

## Deployments and hosts from entity events

With [entity events](entity-events.md) on, the map reads the view
`entities_current`. Each entity is a node with a `liveness`: `live`,
`expired` or `gone`. The map draws an expired or a gone node dimmed, and
the drawer says which.

| Entity type | Node | Linked by |
|---|---|---|
| `k8s.deployment` | the workload `wl:<namespace>/deployment/<name>` | `runs_on` from each service whose spans name its `k8s.namespace.name` and `k8s.deployment.name` |
| `host`, with `host.id` | `host:<host.id>`, named by its `host.name`, else its `host.id` | `runs_on` from each service whose span resource has the same `host.id`. Never guessed from a name |
| `k8s.node` | a host, named by its `k8s.node.name` | `runs_on` from each pod that names it in `k8s.node.name` |
| `host` with no `host.id` | a host, named by what identifies it | |
| `k8s.statefulset`, `k8s.daemonset`, `k8s.replicaset`, `k8s.replicationcontroller`, `k8s.job`, `k8s.cronjob` | the workload `wl:<namespace>/<kind>/<name>`, joined to the manifest workload of that name, or new | |
| `k8s.pod`, `container`, `k8s.namespace` and any other type | a node of its own on the ring of workloads, named by `<type>.name`, else by what identifies it | A pod hangs from its workload, a container from the pod with its `k8s.pod.uid` |

- A pod hangs from the workload that `k8s.workload.kind` and
  `k8s.workload.name` name, else from its deployment, stateful set, daemon
  set, cron job, job or replica set: the first that is on the map.
- An entity with no owner on the map hangs from the unassigned unit.
- Each of hosts and other entities stops at 5,000 a map, and the map says
  `truncated`. A cluster reports a pod for every replica: narrow the map
  with `env`, or leave pods out of the Collector pipeline.
- With the flag off the map reads no entities, also none stored before.

![The Star Map with a stateful set, its pod message-queue-0, the container broker of that pod and the node worker-1 the pod runs on](../images/3.0/screenshots/starmap-entities.png)

## What a host, a service and a peer say about themselves

The drawer of a host, a service or an external peer lists what telemetry
says it is. In the API these are the `details` of the node. Nothing checks
them: they are what the senders said. Each detail lists at most ten
values, sorted, and sets `more` when there were more.

| Detail | Host, from its entity | Service, from its spans | External peer, from the client spans that call it |
|---|---|---|---|
| `host_id`, `host_name` | `host.id`, `host.name` | `host.name` of the resource | |
| `ip` | `host.ip` | `k8s.pod.ip` of the resource | |
| `mac`, `arch`, `host_type` | `host.mac`, `host.arch`, `host.type` | | |
| `os`, `os_version` | the first of `os.description`, `os.name` and `os.type`; `os.version` | | |
| `cloud`, `region`, `zone` | `cloud.provider`, `cloud.region`, `cloud.availability_zone` | | |
| `version` | | `service.version` | |
| `endpoint` | | `server.address` and `server.port` of its server spans | `server.address` and `server.port` |
| `network_peer` | | | `network.peer.address` and `network.peer.port` |
| `transport`, `protocol` | | | `network.transport`; `network.protocol.name` and `network.protocol.version` |
| `database` | | | the first of `db.namespace` and `db.name` |
| `db_instance` | | | the first of `db.instance.id`, `oracle.db.instance.name`, `db.mssql.instance_name`, `elasticsearch.node.name`, `db.elasticsearch.node.name`, `cassandra.coordinator.id` and `db.cassandra.coordinator.id` |

The service `checkout` above, its host and its database, as the API gives
them. The answer is cut to some of the `details`:

```json
[
  {"id": "host:9f2c", "details": [
    {"key": "host_id", "values": ["9f2c"], "more": false},
    {"key": "host_name", "values": ["node-a"], "more": false},
    {"key": "ip", "values": ["10.0.0.4", "fd00::4"], "more": false},
    {"key": "os", "values": ["Ubuntu 24.04.1 LTS"], "more": false},
    {"key": "region", "values": ["eu-north-1"], "more": false}]},
  {"id": "svc:checkout", "details": [
    {"key": "host_name", "values": ["node-a"], "more": false},
    {"key": "ip", "values": ["10.1.2.3"], "more": false},
    {"key": "version", "values": ["0.9.0", "1.0.0"], "more": false},
    {"key": "endpoint", "values": ["checkout.internal:8080"], "more": false}]},
  {"id": "ext:orders", "technology": "postgresql", "details": [
    {"key": "endpoint", "values": ["db-replica.internal", "db.internal:6543"], "more": false},
    {"key": "network_peer", "values": ["[fd00::9]:6543"], "more": false},
    {"key": "transport", "values": ["tcp"], "more": false},
    {"key": "database", "values": ["orders"], "more": false},
    {"key": "db_instance", "values": ["pg-prod-1"], "more": false}]}
]
```

- An address is in lower case: `Checkout.Internal` reads `checkout.internal`.
- A port that is not a number is left out, so `db-replica.internal` stands
  alone.
- A detail never names a node or joins two. Two addresses of one database
  stay one node with two values.
- The semantic conventions have no single attribute for the instance of a
  database. To show an id of your own, such as the DBID of an Oracle
  database, set `db.instance.id` on the client spans that call it.
- `host_metrics` sends a host with no description. The daemon fills it
  from the resource that gives the host its `host.id`; see
  [Describe a host](entity-events.md#describe-a-host).

| Host | Service | External peer |
|---|---|---|
| ![The drawer of the host node-a: its host id, IP and MAC addresses, architecture, type, operating system, cloud, region and zone](../images/3.0/screenshots/starmap-details-host.png) | ![The drawer of the service checkout: it runs on node-a and node-b, has two IP addresses and two versions, and was reached at checkout.shop.svc:8080](../images/3.0/screenshots/starmap-details-service.png) | ![The drawer of the external peer payments-db: address payments-db.internal:5432, network peer 10.0.3.17:5432, transport tcp, protocol postgresql/3.0, database payments and database instance pg-payments-eu-1](../images/3.0/screenshots/starmap-details-database.png) |

## Next

- [Star Map from files](star-map-files.md): the org file, the register,
  manifests and the topology.
- [Auto-instrumentation](otel-autoinstrumentation.md): set the attributes in your services.
- [Star Map mapping](../reference/star-map-mapping.md): each kind next to
  OpenTelemetry, Backstage, Dynatrace and the DORA register.
