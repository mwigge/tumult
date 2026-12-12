---
title: Entity events
parent: Send telemetry
grand_parent: Guides
nav_order: 3
summary: "Track what exists and for how long"
---

# Entity events

An OpenTelemetry Collector can report the hosts, pods and deployments it
sees as *entity events*. `tumultd` can store them as entities with a
lifetime and tell you what exists, what went silent and what was deleted.
This is off by default: the specification is still in Development. With
it on, the Star Map shows every entity they report (each host, node,
deployment, pod and container, and any other type), with
its liveness (see [Star Map data](star-map-data.md#deployments-and-hosts-from-entity-events)).
The scores do not read entities yet.

The Krönika demo has entity events on
(`docker/docker-compose.kronika.yml`), and the collector of `make demo`
sends it the host the demo runs on. A real install keeps the default: off.

![How entity events travel from the Collector into the lake: the daemon keeps the allowed types, fills a host from its resource, stores the current state, and the Star Map and the entity list read the same view](../images/3.0/diagrams/flow-entity-events.svg)

## Switch it on

| Variable | Default | Meaning |
|---|---|---|
| `KRONIKA_ENTITY_EVENTS` | off | `1`, `true`, `yes` or `on` stores entity events as entities. Read at start |
| `KRONIKA_ENTITY_LABEL_ALLOW` | empty | Kubernetes labels to keep, such as `team,app.kubernetes.io/name` |
| `KRONIKA_ENTITY_ATTRIBUTE_ALLOW` | empty | More description keys to keep: a whole key, or a start followed by `*` |
| `KRONIKA_ENTITY_MAX_PER_ENVIRONMENT` | `50000` | Most entities in one environment. The lake holds four times as many |

With the flag off, an entity event is a log record, stored whole in
`logs`, labels and annotations included.

## Collector configuration

Give entity events a logs pipeline of their own:

```yaml
receivers:
  host_metrics:
    collection_interval: 30s
    metadata_collection_interval: 1m
    scrapers:
      memory:
  k8s_cluster:                       # remove on docker-only stacks
    collection_interval: 30s
    metadata_collection_interval: 5m
processors:
  resourcedetection:
    detectors: [system]
    system:
      hostname_sources: [os]
      resource_attributes:
        host.id:
          enabled: true
  batch:
exporters:
  otlp/tumultd:                      # otelarrow/tumultd works the same way
    endpoint: ${env:TUMULTD_OTLP_ENDPOINT:-tumultd.host:14317}
    tls:
      insecure: true
    headers:
      authorization: "Bearer ${env:KRONIKA_INGEST_TOKEN}"
service:
  pipelines:
    logs/entity_events:
      receivers: [host_metrics, k8s_cluster]
      processors: [resourcedetection, batch]
      exporters: [otlp/tumultd]
```

`resourcedetection` gives a host its `host.id`; a host event without one
is dropped. `metadata_collection_interval` is how often an entity
reports. The daemon reads the default form of the Collector and the form
of the specification (a Collector feature gate).

### Describe a host

`host_metrics` sends the host with a type and nothing else. So the daemon
takes the `host.id` from the resource, and with it what the resource says
about that host: its `host.*`, `os.*` and `cloud.*` attributes. They are
stored in the description under the rules of [What is stored](#what-is-stored).
What the event says itself comes first. A host event that carries its own
id is described by the event alone.

`resourcedetection` writes `host.name` and `os.type` by default. Turn on
the rest you want on the [Star Map](star-map-data.md#what-a-host-a-service-and-a-peer-say-about-themselves):

```yaml
processors:
  resourcedetection:
    detectors: [system]
    system:
      hostname_sources: [os]
      resource_attributes:
        host.id:
          enabled: true
        host.ip:
          enabled: true
        host.mac:
          enabled: true
        host.arch:
          enabled: true
        os.description:
          enabled: true
        os.version:
          enabled: true
```

A cloud detector (`ec2`, `gcp`, `azure`) adds `cloud.provider`,
`cloud.region`, `cloud.availability_zone` and `host.type`. A Collector in
a container reports the name and the addresses of the container, unless
it runs on the network of the host: the demo leaves them off for that
reason.

The Star Map puts a service on a host only when the spans of the service
carry the same `host.id`. A Collector on the same host can add it: put
`resourcedetection` in the traces pipeline too, with `override: false`,
so a span that names its own `host.id` keeps it. The demo does this in
`docker/tumult-collector/tumultd.yaml`.

## What is stored

`entity_versions` keeps one row per distinct state of an entity, not one
per report. A thousand reports of the same state are one row. A new
state opens a new row and keeps the old one as history. The view
`entities_current` adds a `liveness`:

| `liveness` | Meaning |
|---|---|
| `live` | A report came within three report intervals, or the entity reports only once |
| `expired` | Not deleted, but silent for more than three report intervals |
| `gone` | A delete event came |

Silence is counted by the daemon's clock. An entity that is gone or
expired is removed 30 days after the daemon last heard of it.

The daemon keeps a description key only when it is listed, because
labels and annotations can hold secrets. The keys kept by default:

| Key | What it is |
|---|---|
| `host.*`, `os.*`, `service.*`, `deployment.*`, `cloud.*`, `ict.*` | Every key in these namespaces |
| `container.image.*`, `container.id`, `container.name`, `container.runtime`, `container.status`, `container.status.reason`, `k8s.container.name` | The container |
| `k8s.workload.kind`, `k8s.workload.name` | The workload an object belongs to |
| `k8s.<kind>.name`, `k8s.<kind>.uid` | Name and uid of the object and its owner, namespace and node |
| `k8s.<kind>.start_time`, `k8s.<kind>.creation_timestamp`, `<kind>.creation_timestamp` | When it started or was created |
| `k8s.<kind>.phase`, `k8s.<kind>.status_reason`, `k8s.node.condition_*` | Its status |
| `schedule`, `concurrency_policy`, `current_revision`, `update_revision` | Cron job and stateful set fields |

A key with a segment that starts with `label`, `annotation` or
`selector` is always removed, unless you name it.
`tumultd_entity_event_keys_filtered_total` counts removed keys.

## Trust

Nothing in an entity event is checked: anyone with the ingest token can
create, change or delete any entity in any environment. `org.yaml` stays
the source of truth. Have senders write a team, not a person, as
`ict.entity.owner`.

## Limits

An event that cannot be stored is dropped, counted by reason in
`tumultd_entity_events_dropped_total` and named in the answer to the
Collector, which does not retry it.

- One export stores at most 10 000 entity events: set `send_batch_max_size`
  of the `batch` processor to 10 000 or less.
- A description may be 64 KiB, and an entity keeps its last 100 rows.
- In a full environment, gone and expired entities make room. Live
  entities are never pushed out.

## Metrics

`GET /metrics` of the daemon has six metrics of entity events. A label
says what each count is about.

| Metric | Type | Label: values |
|---|---|---|
| `tumultd_entity_events_total` | counter | `outcome`: `opened` (a new row), `refreshed` (the same state as the last row), `tombstoned` (a delete), `stale_state` (not newer than the last row), `delete_unknown`, `delete_repeated`, `delete_out_of_order`, `entity_limit` (a new entity in a full environment or lake) |
| `tumultd_entity_events_dropped_total` | counter | `reason`: `unknown_kind`, `no_type`, `no_identity`, `malformed`, `oversized`, `export_limit` (more than 10 000 in one export), `non_string_id` |
| `tumultd_entity_versions_pruned_total` | counter | `reason`: `version_cap` (past the last 100 rows of an entity), `retention` (gone or expired for more than 30 days) |
| `tumultd_entity_evictions_total` | counter | `reason`: `gone`, `expired`, `unreported`: why an entity was removed, with all its rows, to make room for a new one |
| `tumultd_entity_versions` | gauge | none: the rows in `entity_versions` after the last batch |
| `tumultd_entity_event_keys_filtered_total` | counter | none: the keys removed from descriptions, see [what is stored](#what-is-stored) |

The other metrics of the daemon are on
[Daemon settings and health](../operate/daemon-settings.md#metrics).

## Read entities

| Request | Returns |
|---|---|
| `GET /api/entities?type=&liveness=&range=&sort=&limit=&cursor=` | The current row of each entity, 100 a page by default, at most 1000 |
| `GET /api/entities/{key}/history?environment=&limit=&cursor=` | Every stored row of one entity, newest first |

Both need the Viewer role and show only your environments. A key looks
like `host|host.id=4c4c4544004d`: percent-encode the whole key in the
path, as `encodeURIComponent` does. For the next page, send the
`next_cursor` of the answer as `cursor`.

`DELETE /api/entities?environment=staging&type=k8s.pod` (Admin role)
removes the entities of one environment, or of one type in it. An entity
that still reports comes back with its next report: rotate the ingest
token to stop a sender.

To switch it off, unset `KRONIKA_ENTITY_EVENTS` and restart. The stored
entities stay readable until you remove them.

## Next

- [Auto-instrumentation](otel-autoinstrumentation.md): the attributes an entity can carry.
- [Observability setup](observability-setup.md): the ingest token and ports.
