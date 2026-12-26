---
title: Name the run, target, fault and outcome
parent: Resilience metadata standard
grand_parent: Reference
nav_order: 1
summary: "The four groups every resilience span carries: experiment, target, fault and outcome"
---

# Name the run, target, fault and outcome

Four groups must be on every experiment: what ran, what it hit, which
fault it injected and how it ended. A backend that reads only these four
can still count runs, faults and recoveries.

![The names of a run: the root span resilience.experiment holds the experiment, target and outcome groups; the step spans hold the fault group; the daemon stores 13 of the names in columns of the spans table.](../images/3.0/diagrams/model-metadata-standard.svg)

## Example: one step and its run

The first step of `examples/postgres-failover.toon` stops the primary
with a plugin:

```toon
target:
  system: demo-postgres
  technology: postgresql
  environment: demo
method[5]:
  - name: stop-the-primary
    activity_type: action
    provider:
      type: script
      plugin: tumult-db-postgres
      function: stop-primary
      ...
  ...
```

Tumult writes the target group on the root span, from the `target` block,
and these names on the span of the step:

```text
span name                    resilience.action
resilience.action.name       stop-the-primary
resilience.activity.type     action
resilience.fault.type        injection
resilience.fault.name        stop-the-primary
resilience.plugin.name       tumult-db-postgres
resilience.target.type       script
resilience.target.name       tumult-db-postgres
resilience.target.component  tumult-db-postgres::stop-primary
```

A tool that follows the whole standard could write the same step as:

```text
resilience.fault.type          termination
resilience.fault.subtype       service-stop
resilience.fault.severity      major
resilience.fault.blast_radius  single-instance
resilience.fault.reversible    true
resilience.fault.plugin        tumult-db-postgres
resilience.fault.action        stop-primary
```

Tumult writes `injection` or `observation` in `fault.type`, not a value of
the closed set. See [What Tumult writes](../resilience-metadata-standard.md#what-tumult-writes).

## Experiment

| Attribute | Type | Level | Meaning | Example |
|---|---|---|---|---|
| `resilience.experiment.id` | `string` | Required | UUID v4 of this run | `07869393-6435-451a-8686-2684fbe031de` |
| `resilience.experiment.name` | `string` | Required | Stable name of the experiment, the same for every run | `PostgreSQL failover to its streaming standby` |
| `resilience.experiment.version` | `string` | Recommended | Version of the definition | |
| `resilience.experiment.suite` | `string` | Optional | Campaign or suite of the experiment | |
| `resilience.experiment.tags` | `string[]` | Optional | Free tags for filters | `["postgres", "dr", "backup", "rpo", "demo"]` |
| `resilience.test.kind` | `string` | Recommended | Discipline: `chaos`, `performance`, `robustness`, `dr`, `security`. A reader counts `load` as `performance` and `dr` towards robustness | `dr` |
| `resilience.experiment.created_by` | `string` | Recommended | User or system that started the run | |
| `resilience.experiment.run_number` | `int` | Recommended | Run counter per experiment name, for trends | |

## Target

| Attribute | Type | Level | Meaning | Values |
|---|---|---|---|---|
| `resilience.target.system` | `string` | Required | Kind of system | `database`, `cache`, `message-broker`, `api`, `container`, `vm`, `host`, `kubernetes`, `network`, `application`, `middleware`, `cloud-service` |
| `resilience.target.technology` | `string` | Required | Product | open, bounded: `postgresql`, `redis`, `kafka`, `nginx` |
| `resilience.target.component` | `string` | Required | Instance. High cardinality | `payments-db-primary` |
| `resilience.target.tier` | `string` | Recommended | Tier | `frontend`, `backend`, `data`, `infrastructure`, `network`, `platform` |
| `resilience.target.criticality` | `string` | Recommended | Business criticality | `critical`, `high`, `medium`, `low` |
| `resilience.target.environment` | `string` | Required | Where the run happens | `production`, `staging`, `development`, `sandbox` |
| `resilience.target.region` | `string` | Optional | Region or data centre | `eu-west-1` |

The `target` block of a Tumult definition is free text: the demo uses
`system: demo-postgres` and `environment: demo`, which are not values of
the closed sets.

## Fault

| Attribute | Type | Level | Meaning | Values |
|---|---|---|---|---|
| `resilience.fault.type` | `string` | Required | Fault category | see [fault types](faults-metrics-conformance.md#fault-types-and-subtypes) |
| `resilience.fault.subtype` | `string` | Required | Fault within the type | see [fault types](faults-metrics-conformance.md#fault-types-and-subtypes) |
| `resilience.fault.severity` | `string` | Required | Expected severity | `minor`, `moderate`, `major`, `catastrophic` |
| `resilience.fault.duration_s` | `float` | Recommended | Planned length of the fault | |
| `resilience.fault.blast_radius` | `string` | Required | Planned scope | `single-instance`, `service`, `availability-zone`, `region`, `global` |
| `resilience.fault.reversible` | `boolean` | Required | Whether the fault can be undone by itself | `true` |
| `resilience.fault.plugin` | `string` | Required | Plugin that injects the fault | `tumult-db-postgres` |
| `resilience.fault.action` | `string` | Required | Action within the plugin | `kill_postgresql_process` |

## Outcome

| Attribute | Type | Level | Meaning | Values |
|---|---|---|---|---|
| `resilience.outcome.status` | `string` | Required | How the run ended | `completed`, `deviated`, `aborted`, `failed`, `interrupted`, `halted` |
| `resilience.outcome.hypothesis_met` | `boolean` | Required | Whether the hypothesis held | |
| `resilience.outcome.deviation_detected` | `boolean` | Required | Whether the system deviated | |
| `resilience.outcome.deviation_magnitude` | `float` | Conditional | Size of the deviation in sigma, when one was detected | |
| `resilience.outcome.recovery_time_s` | `float` | Recommended | Seconds until the target recovered | |
| `resilience.outcome.mttr_s` | `float` | Recommended | Mean time to recovery, the same as `resilience.post.recovery_time_s` | |
| `resilience.outcome.impact_observed` | `boolean` | Recommended | Whether the probes saw an outage after the fault started | |
| `resilience.outcome.recovered` | `boolean` | Conditional | Whether the target came back from the outage while the run watched, when the run has an RTO and saw an outage | |
| `resilience.outcome.rto_target_s` | `float` | Conditional | The recovery time objective, when the run declares one | |
| `resilience.outcome.rto_state` | `string` | Conditional | The verdict on the RTO, when the run declares one | `met`, `breached`, `inconclusive` |
| `resilience.outcome.rpo_target_s` | `float` | Conditional | The recovery point objective, when the run declares one | |
| `resilience.outcome.rpo_measured_s` | `float` | Conditional | Seconds of data lost, when the run measured them | |
| `resilience.outcome.rpo_state` | `string` | Conditional | The verdict on the RPO, when the run has one | `met`, `breached`, `inconclusive` |
| `resilience.outcome.data_loss` | `boolean` | Recommended | Whether data was lost | |
| `resilience.outcome.rollback_executed` | `boolean` | Required | Whether a rollback ran | |
| `resilience.outcome.rollback_success` | `boolean` | Conditional | Whether the rollback worked, when one ran | |

## How a status maps to a verdict

| `outcome.status` | Verdict a reader gives it |
|---|---|
| `completed` | pass |
| `deviated`, `failed`, `halted` | fail |
| `aborted`, `interrupted` | no evidence |

`tumult compliance` counts runs this way. See
[What the summary counts](../regulatory-mapping.md#what-the-summary-counts).
