---
title: Ideas from auto-ontology
parent: Concepts
nav_order: 6
summary: "What the Star Map took from NVIDIA auto-ontology, and why Tumult runs no model to build it"
---

# Ideas from auto-ontology

In Tumult 3.0.8 the [Star Map](../guides/star-map.md) grew. It now shows
databases and vendor APIs, every function of your register, and
deployments with their liveness. The ideas came from a study of NVIDIA
auto-ontology. The software did not come with them.

## What auto-ontology is

[NVIDIA auto-ontology](https://github.com/NVIDIA/auto-ontology) builds a
semantic layer, so that people can ask questions of SQL databases in plain
words.

| | auto-ontology |
|---|---|
| Reads | Database schemas, keys, sample values and query history |
| Writes | Business terms, column mappings, joins and SQL metrics |
| Needs | A large language model, an embedder and a reranker for each naming step; Postgres and four services |
| Does not read | Telemetry, runbooks or documents |

It does not build a graph of systems, so it does not fit the Star Map as
it is.

## What Tumult took

Its best parts are the rules around the model:

- Every fact keeps its source.
- A proposal is checked against the data before it is kept.
- A person certifies a proposal.
- Copies of one thing are found by rules, such as a shared key, a name or
  shared neighbours, with a minimum count.

## Why not the software

- **No model in Tumult.** The map grows by rules in Rust over data the lake
  already holds. They cost nothing, need no GPU and work offline.
- **A suggestion is never evidence.** Nothing suggested is drawn on the
  map. A suggestion goes to a file or a list.
- **A person reviews.** A suggestion becomes a fact only when a person
  imports it. Then it is declared, and it keeps that source.

## What 3.0.8 built

```mermaid
flowchart LR
  accTitle: How the Star Map grows by rules, with no model
  accDescr: Spans, org.yaml, manifests, entity events and the topology file feed rules in Tumult. The rules put external peers, functions and deployments on the Star Map, and count the critical functions that reach each peer. Two rules only suggest: tumult topology suggest writes a file, and possibly the same is a list in the drawer. A person reviews both. A file the person imports becomes the declared topology.
  subgraph src["Sources"]
    spans["Spans and client spans"]
    org["org.yaml: units, functions"]
    man["Manifests"]
    ent["Entity events, flag on"]
    topo["Topology file"]
  end
  subgraph rules["Rules in Tumult, no model"]
    ext["External peers"]
    fn["Functions of the register"]
    dep["Deployments with liveness"]
    conc["Concentration count"]
    dup["Possibly the same"]
    sug["tumult topology suggest"]
  end
  map["Star Map: telemetry, observed, evidence, declared"]
  file["Proposal file"]
  list["List in the drawer"]
  person{"A person reviews"}
  spans --> ext --> map
  org --> fn --> map
  ent --> dep --> map
  man --> map
  topo --> map
  map --> conc --> map
  map --> dup --> list --> person
  map --> sug --> file --> person
  person -->|"tumult topology import"| topo
```

| Rule | What you see | Source of the fact |
|---|---|---|
| External peers from client spans | `ext:` nodes and `CALLS` to them | observed |
| The function register | every function, also a silent one | declared |
| Entity events, flag on | deployments with their liveness | telemetry |
| Concentration | how many critical or important functions reach a peer | counted on the map |
| Possibly the same | pairs in the drawer | a suggestion |
| `tumult topology suggest` | a topology file to review | a suggestion |

## Next

- [Star Map data](../guides/star-map-data.md): where each part of the map
  comes from.
- [Star Map mapping](../reference/star-map-mapping.md): each kind and
  relation next to OpenTelemetry, Backstage, Dynatrace and the DORA register.
