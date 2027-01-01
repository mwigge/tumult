---
title: Star Map from telemetry
parent: Read the evidence
grand_parent: Guides
nav_order: 1.6
summary: "How spans, client spans and entity events put services, peers, workloads and hosts on the Star Map"
---

# Star Map from telemetry

Each span your services send puts its service on the
[Star Map](star-map.md), with its system, function and team. This page
shows which attribute makes which node and edge.

![The Star Map: node kinds and how they link](../images/3.0/diagrams/erd-star-map.svg)

## Set the attributes once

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

`ledger` sends a span whose parent is that span. The org file has the team
`db-team` under `data`. The map then holds:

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

- An entity id is in lower case on the map; the label keeps it as sent.
- `malformed_id`: the agreed form is lower-case parts joined by `-`, such
  as `cif-0042`, at most 63 characters.

The demo has a service `checkout` too, declared in its topology file. With the
focus on it and depth 1, the map shows it with its direct neighbours:

![The Star Map of the demo focused on svc:checkout with depth 1: cdn-edge needs it, and it needs api-worker and session-cache](../images/3.1.2/screenshots/starmap-spine-checkout.png)

Spans show within 30 seconds; `Cache-Control: no-cache` gets a map at most
2 seconds old. A service with no span in the range is not on the map,
unless a topology file or a function names it.

![The Star Map with the tooltip of a CALLS edge: 1204 calls, 3 errors, source observed](../images/3.0/screenshots/starmap-data-edge.png)

## Calls to databases and other peers

A client span with no child span is a call to a peer that sends no spans:
a database, a broker or a vendor API.

| Span attribute | On the map |
|---|---|
| The first of `server.service.name`, `service.peer.name`, `peer.service`, `db.namespace` and `server.address` | an external peer, `ext:<name>`, with a `calls` edge from the service, source `observed`. An address is in lower case, with no port |
| `db.system.name` | the technology of the peer, such as `postgresql`. Never its name, so two databases stay two nodes |

| Client span of `checkout` | Peer on the map |
|---|---|
| `db.system.name=postgresql`, `db.namespace=orders`, `server.address=DB.internal` | `ext:orders`, technology `postgresql`: `db.namespace` comes first |
| Any client span of `tumult`, `tumult-mcp` or `tumultd` | none: these are probes of what Tumult tests |
| Past 5,000 pairs of caller and peer | the map says `truncated` |

Each key is in [Star Map mapping](../reference/star-map-mapping.md#ext-peers).

## Deployments and hosts from entity events

With [entity events](entity-events.md) on, the map reads the view
`entities_current`. An `expired` or `gone` entity is drawn dimmed.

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
- An entity with no owner hangs from the unassigned unit.
- The page calls a `k8s.pod` a pod, a `container` a container and a
  `k8s.node` a node. In the API their `kind` is `workload` or `host`, and
  the detail `entity_type` has the exact type.
- Hosts, and other entities, stop at 5,000 a map (`truncated`). Narrow with
  `env`, or leave pods out of the Collector pipeline.
- With the flag off the map reads no entities, not even stored ones.

![The Star Map with a stateful set, its pod message-queue-0, the container broker of that pod and the node worker-1 the pod runs on](../images/3.2.0/screenshots/starmap-entities-sources.png)

## What a host, a service and a peer say about themselves

The drawer lists what telemetry says a node is: the `details` of the node
in the API, unchecked. Each detail has at most ten values, sorted, and
`more` when there were more. Its `source` says who told Tumult:

| `source` | The drawer says | Who told it |
|---|---|---|
| `entity_events` | Told by entity events | the platform it runs on, such as Kubernetes through a Collector |
| `own_spans` | From its own traces | the service itself |
| `caller_spans` | Seen by its callers | the services that call it. It sends no traces of its own |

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

`checkout`, its host and its database, cut short:

```json
[
  {"id": "host:9f2c", "details": [
    {"key": "host_id", "source": "entity_events", "values": ["9f2c"], "more": false},
    {"key": "host_name", "source": "entity_events", "values": ["node-a"], "more": false},
    {"key": "ip", "source": "entity_events", "values": ["10.0.0.4", "fd00::4"], "more": false},
    {"key": "os", "source": "entity_events", "values": ["Ubuntu 24.04.1 LTS"], "more": false},
    {"key": "region", "source": "entity_events", "values": ["eu-north-1"], "more": false}]},
  {"id": "svc:checkout", "details": [
    {"key": "host_name", "source": "own_spans", "values": ["node-a"], "more": false},
    {"key": "ip", "source": "own_spans", "values": ["10.1.2.3"], "more": false},
    {"key": "version", "source": "own_spans", "values": ["0.9.0", "1.0.0"], "more": false},
    {"key": "endpoint", "source": "own_spans", "values": ["checkout.internal:8080"], "more": false}]},
  {"id": "ext:orders", "technology": "postgresql", "details": [
    {"key": "endpoint", "source": "caller_spans", "values": ["db-replica.internal", "db.internal:6543"], "more": false},
    {"key": "network_peer", "source": "caller_spans", "values": ["[fd00::9]:6543"], "more": false},
    {"key": "transport", "source": "caller_spans", "values": ["tcp"], "more": false},
    {"key": "database", "source": "caller_spans", "values": ["orders"], "more": false},
    {"key": "db_instance", "source": "caller_spans", "values": ["pg-prod-1"], "more": false}]}
]
```

- Addresses are in lower case. A port that is not a number is left out.
- A detail never names or joins nodes: two addresses of one database stay
  one node with two values.
- To show your own instance id, such as an Oracle DBID, set
  `db.instance.id` on the client spans.
- A `host_metrics` host is described from the resource with its `host.id`;
  see [Describe a host](entity-events.md#describe-a-host).

| Host | Service | External peer |
|---|---|---|
| ![The drawer of the host node-a: its host id, IP and MAC addresses, architecture, type, operating system, cloud, region and zone](../images/3.0/screenshots/starmap-details-host.png) | ![The drawer of the service checkout: it runs on node-a and node-b, has two IP addresses and two versions, and was reached at checkout.shop.svc:8080](../images/3.0/screenshots/starmap-details-service.png) | ![The drawer of the external peer payments-db: address payments-db.internal:5432, network peer 10.0.3.17:5432, transport tcp, protocol postgresql/3.0, database payments and database instance pg-payments-eu-1](../images/3.0/screenshots/starmap-details-database.png) |

## Next

- [Star Map from files](star-map-files.md): the org file, the register,
  manifests and the topology.
- [Auto-instrumentation](otel-autoinstrumentation.md): set the attributes in your services.
- [Star Map mapping](../reference/star-map-mapping.md): each kind next to
  OpenTelemetry, Backstage, Dynatrace and the DORA register.
