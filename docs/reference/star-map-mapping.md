---
title: Star Map mapping
parent: Reference
nav_order: 7
summary: "Each Star Map kind and relation next to OpenTelemetry, Backstage, Dynatrace and the DORA register of information"
---

# Star Map mapping

Each node kind and relation of the [Star Map](../guides/star-map.md), next
to the closest term in OpenTelemetry, Backstage, Dynatrace and the DORA
register of information. "None" means there is no match. Tumult reads
OpenTelemetry and the register you import. It does not read Backstage or
Dynatrace data.

![The Star Map: node kinds and how they link](../images/3.0/diagrams/erd-star-map.svg)

## One service in four vocabularies

The service `checkout` of the shop sends spans with
`ict.entity.id=cif-0042` and calls its Postgres database `orders`. The
same things in each tool:

| On the Star Map | OpenTelemetry | Backstage | Dynatrace | DORA register |
|---|---|---|---|---|
| `svc:checkout` | `service.name=checkout` | Component `checkout`, type `service` | `SERVICE` checkout | none |
| `sys:demo/shop` | `resilience.target.system=shop` (Tumult's) | System `shop` | none | none |
| `ent:cif-0042` | `ict.entity.id=cif-0042` (Tumult's) | none | none | the function `cif-0042` of B_06.01 |
| `ext:orders`, technology `postgresql` | a `CLIENT` span with `db.namespace=orders` and `db.system.name=postgresql` | Resource `orders`, type `database` | `DB_DATABASE_POSTGRES`, when Dynatrace monitors it | none: a database is not a provider |
| `svc:checkout\|calls\|ext:orders` | the client span | none | `calls` | none |

A suggestion is never evidence: the map draws only what telemetry, runs,
manual records and your own files say. How each kind gets on the map is
on [Star Map data](../guides/star-map-data.md); how the register is set
against the peers is in
[Reconcile the register](../guides/dora-score.md#reconcile-the-register-with-what-tumult-sees).

## Node kinds

| Kind | Id | On the map | OpenTelemetry | Backstage | Dynatrace | DORA register |
|---|---|---|---|---|---|---|
| `org` | `org:<path>` | a unit of `org.yaml` | none | [Group](https://backstage.io/docs/features/software-catalog/system-model), or Domain for `kind: domain` | an [ownership team](https://docs.dynatrace.com/docs/deliver/ownership) | none; the `legal_entities` of `org.yaml` match [B_01.02](https://eur-lex.europa.eu/eli/reg_impl/2024/2956/oj), but they are not on the map |
| `entity` | `ent:<id>` | an ICT entity, `ict.entity.id`: one business function | none; `ict.entity.*` is Tumult's | none | none | a function of [B_06.01](https://eur-lex.europa.eu/eli/reg_impl/2024/2956/oj) |
| `system` | `sys:<env>/<system>` | `resilience.target.system` | none; Tumult's attribute | [System](https://backstage.io/docs/features/software-catalog/system-model) | none | none |
| `component` | `cmp:<env>/<system>/<name>` | `resilience.target.component` | none; Tumult's attribute | [Component](https://backstage.io/docs/features/software-catalog/descriptor-format) with `spec.system` | none | none |
| `service` | `svc:<name>` | `service.name` on spans | [`service.name`](https://opentelemetry.io/docs/specs/semconv/registry/attributes/service/) | [Component](https://backstage.io/docs/features/software-catalog/descriptor-format) of type `service` | [`SERVICE`](https://docs.dynatrace.com/docs/semantic-dictionary/model/smartscape/core) | none |
| `workload` | `wl:<ns>/<kind>/<name>` | a Deployment, StatefulSet or DaemonSet | [`k8s.deployment.name`](https://opentelemetry.io/docs/specs/semconv/registry/attributes/k8s/), `k8s.statefulset.name`, `k8s.daemonset.name` | none | [`K8S_DEPLOYMENT`](https://docs.dynatrace.com/docs/semantic-dictionary/model/smartscape/k8s), `K8S_DAEMONSET` | none |
| `host` | `host:<host.id>` | a host that [entity events](../guides/entity-events.md) report, when they are on | the entity type `host`, known by [`host.id`](https://opentelemetry.io/docs/specs/semconv/registry/attributes/host/) and named by `host.name` | [Resource](https://backstage.io/docs/features/software-catalog/descriptor-format) | [`HOST`](https://docs.dynatrace.com/docs/semantic-dictionary/model/smartscape/core) | none |
| `ext` | `ext:<name>` | a peer that sends no spans: a database, a broker, a vendor API | a [`CLIENT` span](https://opentelemetry.io/docs/specs/otel/trace/api/#spankind) with a peer key, see [ext peers](#ext-peers) | [Resource](https://backstage.io/docs/features/software-catalog/descriptor-format), such as type `database` | a database such as [`DB_DATABASE_POSTGRES`](https://docs.dynatrace.com/docs/semantic-dictionary/model/smartscape/core), only when Dynatrace monitors it | none; see [not a provider](#an-ext-node-is-not-a-provider) |
| `def` | `def:<registry id>`, or `def:name/<title>` | an experiment definition | none | none | none | none |
| `run` | `run:<id>`; a manual record `man:<id>` | one run of an experiment, only with `include=runs` | none; a run is a trace of `resilience.*` spans | none | none | none |
| `slo` | `slo:<id>` | an [SLO](../guides/slis-and-slos.md#define-and-follow-slos-in-krönika) of the lake, a draft or active, as `slo:<id>`; a retired one is not on the map. Its `slo` field holds its status, target, window, attainment and error budget left | none | none | a [service-level objective](https://docs.dynatrace.com/docs/deliver/service-level-objectives) | none |
| `article` | `compliance:<framework>/<control>` | an article of a regulation, such as DORA Art. 25 | none | none | none | none; the article is in the [act](https://eur-lex.europa.eu/eli/reg/2022/2554/oj), not in the register |
| `gap` | `gap:<plugin>::<action>` | a fault that no stored run injected | none | none | none | none |
| `cluster` | `cluster:<parent>` | nodes folded to fit the budget; drawing only | none | none | none | none |

## Relations

| Relation | From, to | Source | OpenTelemetry | Backstage | Dynatrace | DORA register |
|---|---|---|---|---|---|---|
| `owns` | org unit to entity | telemetry, declared | none; `ict.entity.owner` is Tumult's | [`ownerOf`](https://backstage.io/docs/features/software-catalog/well-known-relations) | an [ownership](https://docs.dynatrace.com/docs/deliver/ownership) tag on a node | none; [B_06.01](https://eur-lex.europa.eu/eli/reg_impl/2024/2956/oj) names the legal entity of a function, not a team |
| `implements` | service or component to entity; entity to system | telemetry, declared | none | none | none | none; [B_02.02](https://eur-lex.europa.eu/eli/reg_impl/2024/2956/oj) links a contracted ICT service to a function, not a system |
| `calls` | service to service or ext node | observed | a parent span and its child in two services; a `CLIENT` span for an ext node | none | [`calls`](https://docs.dynatrace.com/docs/semantic-dictionary/model/smartscape) | none |
| `runs_on` | service, component or system to workload; service to host | telemetry, declared | the [`k8s.*`](https://opentelemetry.io/docs/specs/semconv/registry/attributes/k8s/) resource attributes of the service; for a host, the `host.id` on the resource of its spans | none | [`runs_on`](https://docs.dynatrace.com/docs/semantic-dictionary/model/smartscape) | none |
| `depends_on` | service to service | declared: the topology file | none | [`dependsOn`](https://backstage.io/docs/features/software-catalog/well-known-relations) | none | none; [Art. 8(1)](https://eur-lex.europa.eu/eli/reg/2022/2554/oj) asks you to document dependencies |
| `tested_by` | system to definition or run; run to definition | evidence | none | none | none | none |
| `broke` | definition or run to system | evidence | none | none | none | none |
| `covers` | definition or manual record to article | evidence, declared | none | none | none | none |
| `measures` | SLO to the service it names; the service counts its SLOs in `slo_count` | declared: the SLOs of the lake | none | none | none | none |

The Star Map page also draws a `PART_OF` arrow from a node to its parent
when no relation joins them. It is not a relation of the API.

## Ext peers

An `ext` node is a peer that your services call but that sends no spans of
its own. It comes from a `CLIENT` span with no child span. The calling
service gets a `CALLS` edge to it, with source `observed`.

```mermaid
flowchart LR
  accTitle: Where an ext node comes from
  accDescr: The checkout service sends a client span with no child span. Its key server.address names the peer payments-db, and db.system.name gives the technology postgresql. The Star Map draws the node ext:payments-db and a CALLS edge from svc:checkout, with source observed.
  span["CLIENT span of checkout,<br/>no child span<br/>server.address=payments-db<br/>db.system.name=postgresql"] --> ext["ext:payments-db<br/>technology: postgresql"]
  svc["svc:checkout"] -->|"CALLS, observed"| ext
```

The name of the peer is the first of these keys with a value. The status is
the one in the OpenTelemetry registry in December 2026.

| Order | Key | Status |
|---|---|---|
| 1 | [`server.service.name`](https://opentelemetry.io/docs/specs/semconv/registry/attributes/server/) | development |
| 2 | [`service.peer.name`](https://opentelemetry.io/docs/specs/semconv/registry/attributes/service/) | deprecated |
| 3 | [`peer.service`](https://opentelemetry.io/docs/specs/semconv/registry/attributes/peer/) | deprecated |
| 4 | [`db.namespace`](https://opentelemetry.io/docs/specs/semconv/registry/attributes/db/) | stable |
| 5 | [`server.address`](https://opentelemetry.io/docs/specs/semconv/registry/attributes/server/) | stable |

- [`db.system.name`](https://opentelemetry.io/docs/specs/semconv/registry/attributes/db/),
  such as `postgresql`, is the technology of the node, never its name. So
  two Postgres databases stay two nodes.
- The spans of Tumult's own runner (service `tumult`: probes, SSH,
  ClickHouse, and `tumult-mcp` in the demo) give no ext node. What the
  runner tests is not a dependency of your system.
- An ext node follows the rule of services: one node, in the smallest
  environment of its callers. It sits under its busiest caller.

Tumult does not read these to name a peer:

| Not read | What it is |
|---|---|
| `db.system`, `db.name`, `net.peer.name` | old names of `db.system.name`, `db.namespace` and `server.address` ([network](https://opentelemetry.io/docs/specs/semconv/registry/attributes/network/)). `db.name` still fills the `database` detail of a peer |
| `PRODUCER` spans and `messaging.*` keys | a message sent to a [broker](https://opentelemetry.io/docs/specs/semconv/registry/attributes/messaging/) |

## An ext node is not a provider

A provider in the register ([B_05.01](https://eur-lex.europa.eu/eli/reg_impl/2024/2956/oj))
is an ICT third-party service provider: a company you have a contract with
([B_02.01](https://eur-lex.europa.eu/eli/reg_impl/2024/2956/oj)). An ext
node is a technical peer: a database, a broker or a host. One provider can
stand behind many ext nodes, and an ext node can be your own. So Tumult
never counts an ext node as a DORA provider.

The `dora` block of an ext node counts the critical or important functions
of the register that reach it through calls. It supports a concentration
review. It is not a count of providers.

You can bind ext nodes to the providers of the register of information you
imported, in the org file. A peer that a function reaches and that no
provider of the register and no own pattern covers carries the risk
`peer_not_in_register`. See
[Reconcile the register](../guides/dora-score.md#reconcile-the-register-with-what-tumult-sees).

## Next

- [Star Map data](../guides/star-map-data.md): where each kind and relation
  comes from.
- [DORA score](../guides/dora-score.md): the function register in `org.yaml`.
- [Ideas from auto-ontology](../concepts/auto-ontology.md): why the map
  grows by rules, and a suggestion is never evidence.
