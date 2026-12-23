---
title: Entity events
parent: Send telemetry
grand_parent: Guides
nav_order: 3
summary: "Track what exists and for how long"
---

# Entity events

An OpenTelemetry Collector can report hosts, pods and deployments as
*entity events*. `tumultd` keeps each as an entity with a history: what
exists, what went silent, what was deleted. Off by default (the
specification is in Development); the scores do not read it yet.

## The data model

![An entity event opens or refreshes a row of entity_versions; the view entities_current keeps the newest row of each entity and adds its liveness; the Star Map and GET /api/entities read that view](../images/3.0/diagrams/erd-entity-events.svg)

The same state reported again is one row. A new state opens a row. A
delete marks the newest row and adds none.

![How entity events travel from the Collector into the lake: the daemon keeps the allowed types, fills a host from its resource, stores the current state, and the Star Map and the entity list read the same view](../images/3.0/diagrams/flow-entity-events.svg)

### The table `entity_versions`

| Column | Type | What it means | Example |
|---|---|---|---|
| `entity_key` | text | The type and the identifying attributes, sorted | `host\|host.id=9f2c` |
| `environment` | text | `resilience.target.environment` of the resource, else `deployment.environment.name`, else `deployment.environment`. Empty when none is set | `demo` |
| `entity_type` | text | The type the event names | `host` |
| `entity_id` | map | The identifying attributes | `{host.id: 9f2c}` |
| `state_hash` | text | The hash of the state. The same hash is the same state | |
| `description` | JSON | The kept descriptive attributes, see [What is stored](#what-is-stored) | `{"host.name": "node-a"}` |
| `relationships` | JSON | The relationships, as sent | `[]` |
| `valid_from_ns` | int | When this state started | |
| `last_seen_ns` | int | The last report of this state, by the sender's clock | |
| `last_received_ns` | int | The last report, by the daemon's clock. Liveness reads this one | |
| `interval_s` | int | Seconds between reports. `0` means the entity reports once | `10` |
| `deleted_at_ns`, `delete_reason` | int, text | Set by a delete event | `scaled_down` |
| `wire_form` | text | `spec` (the form of the specification) or `legacy` (the earlier form of the Collector) | `spec` |
| `observer` | text | `token:default` when the ingest token carried it, `anonymous` without one | `token:default` |
| `schema_url` | text | The schema URL of the sender, when it sent one | |

### The view `entities_current`

The newest row of each entity in each environment, plus `liveness`:

| `liveness` | When |
|---|---|
| `live` | A report came within three report intervals, or the entity reports only once |
| `expired` | Not deleted, but silent for more than three report intervals |
| `gone` | A delete event came |

Gone and expired entities are removed 30 days after the last report.

## A worked example: the life of one pod

A pod with uid `a` in `prod`, reported every hour:

| Time | Event | Outcome | Rows of `k8s.pod\|k8s.pod.uid=a` |
|---|---|---|---|
| 10:00 | state, `k8s.pod.name: checkout-1`, phase `Pending` | `opened` | 1 |
| 11:00 | the same state again | `refreshed`: `last_seen_ns` and `last_received_ns` move | 1 |
| 12:00 | state, phase `Running` | `opened`: a new row; the first row is history | 2 |
| 12:30 | delete, reason `scaled_down` | `tombstoned`: the newest row gets `deleted_at_ns` | 2 |
| 12:45 | delete again | `delete_repeated`: nothing changes | 2 |

After 12:30 the view says `gone` and the Star Map dims the pod. A later
state makes it live again. Each outcome is counted in
[`tumultd_entity_events_total`](#metrics).

![The Star Map with the deployment checkout-v1 open: entity events reported it deleted, so it is drawn grey with a dashed ring](../images/3.0/screenshots/starmap-deployments.png)

## Switch it on

| Variable | Default | Meaning |
|---|---|---|
| `KRONIKA_ENTITY_EVENTS` | off | `1`, `true`, `yes` or `on` stores entity events as entities. Read at start |
| `KRONIKA_ENTITY_LABEL_ALLOW` | empty | Kubernetes labels to keep, such as `team,app.kubernetes.io/name` |
| `KRONIKA_ENTITY_ATTRIBUTE_ALLOW` | empty | More description keys to keep: a whole key, or a start followed by `*` |
| `KRONIKA_ENTITY_MAX_PER_ENVIRONMENT` | `50000` | Most entities in one environment. The lake holds four times as many |

Off, an entity event is stored whole in `logs`. The demo has it on
(`docker/docker-compose.kronika.yml`). Switched off again, stored entities
stay readable.

## Collector configuration

A logs pipeline of their own:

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
    endpoint: ${env:TUMULTD_OTLP_ENDPOINT:-tumultd:4317}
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

`tumultd:4317` is the daemon of the demo, for a Collector on its network
`tumult-demo`. The port 14317 of the demo is on 127.0.0.1, so a container does
not reach it through the address of the host. For another daemon, set
`TUMULTD_OTLP_ENDPOINT`.

A host event without `host.id` (from `resourcedetection`) is dropped.
`metadata_collection_interval` is the report interval. Both wire forms are
read.

### Describe a host

`host_metrics` sends only a type, so the daemon fills `host.id`, `host.*`,
`os.*` and `cloud.*` from the resource; the event's own values win. Turn
on what the
[Star Map](star-map-telemetry.md#what-a-host-a-service-and-a-peer-say-about-themselves)
drawer should show:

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

| To | Do |
|---|---|
| Add cloud keys | A detector `ec2`, `gcp` or `azure`: `cloud.provider`, `cloud.region`, `cloud.availability_zone`, `host.type` |
| Avoid container addresses | A Collector in a container reports its own name and addresses unless on the host network; the demo leaves them off |
| Put a service on its host | The spans need the same `host.id`: `resourcedetection` in the traces pipeline with `override: false`, as `docker/tumult-collector/tumultd.yaml` does |

## What is stored

Only listed keys are kept (labels can hold secrets). The defaults:

| Key | What it is |
|---|---|
| `host.*`, `os.*`, `service.*`, `deployment.*`, `cloud.*`, `ict.*` | Every key in these namespaces |
| `container.image.*`, `container.id`, `container.name`, `container.runtime`, `container.status`, `container.status.reason`, `k8s.container.name` | The container |
| `k8s.workload.kind`, `k8s.workload.name` | The workload an object belongs to |
| `k8s.<kind>.name`, `k8s.<kind>.uid` | Name and uid of the object and its owner, namespace and node |
| `k8s.<kind>.start_time`, `k8s.<kind>.creation_timestamp`, `<kind>.creation_timestamp` | When it started or was created |
| `k8s.<kind>.phase`, `k8s.<kind>.status_reason`, `k8s.node.condition_*` | Its status |
| `schedule`, `concurrency_policy`, `current_revision`, `update_revision` | Cron job and stateful set fields |

A key with a segment starting `label`, `annotation` or `selector` is
removed unless you name it.

## Trust and limits

Nothing is checked: the ingest token can change any entity. `org.yaml`
stays the source of truth. Write a team, not a person, as
`ict.entity.owner`.

| Limit | Value | When it is reached |
|---|---|---|
| Entity events in one export | 10 000 | The rest are dropped as `export_limit`. Set `send_batch_max_size` of `batch` to 10 000 or less |
| Size of a description | 64 KiB | The event is dropped as `oversized` |
| Rows kept for one entity | 100 | The oldest go, as `version_cap` |
| Entities in one environment | `KRONIKA_ENTITY_MAX_PER_ENVIRONMENT` | Gone and expired entities make room. A live entity is never pushed out |

A dropped event is counted and named in the answer; the Collector does not
retry it.

## Metrics

On `GET /metrics`:

| Metric | Type | Label: values |
|---|---|---|
| `tumultd_entity_events_total` | counter | `outcome`: `opened` (a new row), `refreshed` (the same state as the last row), `tombstoned` (a delete), `stale_state` (not newer than the last row), `delete_unknown`, `delete_repeated`, `delete_out_of_order`, `entity_limit` (a new entity in a full environment or lake) |
| `tumultd_entity_events_dropped_total` | counter | `reason`: `unknown_kind`, `no_type`, `no_identity`, `malformed`, `oversized`, `export_limit` (more than 10 000 in one export), `non_string_id` |
| `tumultd_entity_versions_pruned_total` | counter | `reason`: `version_cap` (past the last 100 rows of an entity), `retention` (gone or expired for more than 30 days) |
| `tumultd_entity_evictions_total` | counter | `reason`: `gone`, `expired`, `unreported`: why an entity was removed, with all its rows, to make room for a new one |
| `tumultd_entity_versions` | gauge | none: the rows in `entity_versions` after the last batch |
| `tumultd_entity_event_keys_filtered_total` | counter | none: the keys removed from descriptions |

Other metrics: [Daemon settings](../operate/daemon-settings.md#metrics).

## Read entities

| Request | Role | Returns |
|---|---|---|
| `GET /api/entities?type=&liveness=&range=&sort=&limit=&cursor=` | Viewer | The current row of each entity, 100 a page by default, at most 1000. `sort` is `key` (the default) or `recent` |
| `GET /api/entities/{key}/history?environment=&limit=&cursor=` | Viewer | Every stored row of one entity, newest first |
| `DELETE /api/entities?environment=staging&type=k8s.pod` | Admin | Removes the entities of one environment, or of one type in it |

A read shows only your environments. Encode the key in the path:
`host%7Chost.id=9f2c`. Page with `next_cursor`.

```sh
curl -s -H "Authorization: Bearer $TOKEN" \
  "$TUMULT_DAEMON_URL/api/entities?type=host&liveness=live"
```

```json
{
  "count": 1,
  "total": 1,
  "truncated": false,
  "next_cursor": null,
  "entities": [
    {
      "entity_key": "host|host.id=9f2c",
      "environment": "demo",
      "entity_type": "host",
      "entity_id": {"host.id": "9f2c"},
      "description": {
        "host.name": "node-a",
        "host.ip": ["10.0.0.4", "fd00::4"],
        "host.arch": "amd64",
        "os.type": "linux",
        "os.description": "Ubuntu 24.04.1 LTS",
        "cloud.provider": "aws",
        "cloud.region": "eu-north-1"
      },
      "relationships": [],
      "interval_s": 10,
      "deleted_at_ns": null,
      "wire_form": "spec",
      "observer": "token:default",
      "liveness": "live"
    }
  ]
}
```

Cut here: the time columns, `delete_reason` and `schema_url`. A purged
entity that still reports comes back; rotate the ingest token to stop it.

## Next

- [Star Map from telemetry](star-map-telemetry.md#deployments-and-hosts-from-entity-events): how the map draws each entity.
- [Auto-instrumentation](otel-autoinstrumentation.md): the attributes an entity can carry.
- [Observability setup](observability-setup.md): the ingest token and ports.
