---
title: tumult-cloud
parent: Plugins
nav_order: 15
---

# tumult-cloud

Start, stop and read the fault experiments of AWS FIS and Azure Chaos
Studio, and stop single EC2 or GCP instances. This native plugin calls the
cloud APIs over HTTPS. It builds no cloud faults of its own: the fault is
in the FIS template or the Chaos Studio experiment.

```mermaid
flowchart LR
    accTitle: How tumult-cloud reaches the clouds
    accDescr: A step calls tumult-cloud. It signs an AWS request with Signature Version 4, or sends a bearer token to Azure or GCP, and calls the API of that cloud.
    step[Step in tumult] --> cloud[tumult-cloud]
    cloud -->|SigV4| aws[AWS FIS and EC2]
    cloud -->|bearer token| azure[Azure Chaos Studio]
    cloud -->|bearer token| gcp[GCP Compute]
```

## Actions

| Action | What it does | Arguments |
|---|---|---|
| `aws_fis_start_experiment` | Starts an FIS experiment from a template | `experiment_template_id` (required), `region` |
| `aws_fis_stop_experiment` | Rollback: stops an FIS experiment. By template, it stops each experiment of the template that is `pending`, `initiating` or `running`, and succeeds when there is none. | `experiment_id` or `experiment_template_id` (one is required), `region` |
| `aws_ec2_stop_instance` | Stops an EC2 instance | `instance_id` (required), `region` |
| `aws_ec2_terminate_instance` | Terminates an EC2 instance. It does not come back. | `instance_id` (required), `region` |
| `azure_chaos_start` | Starts a Chaos Studio experiment | `subscription`, `resource_group`, `experiment_id` (all required) |
| `azure_chaos_cancel` | Rollback: cancels a Chaos Studio experiment | `subscription`, `resource_group`, `experiment_id` (all required) |
| `gcp_compute_stop_instance` | Stops a Compute Engine instance | `project`, `zone`, `instance` (all required) |

`region` is optional. Without it, Tumult reads `AWS_REGION`, then
`AWS_DEFAULT_REGION`. An experiment file seldom knows the ID that FIS
gives a new experiment, so stop it by `experiment_template_id`.

## The forms of the ids

Each id goes into the path, the query or the body of a call only in the
form its provider gives it, less the characters that change a URL (`/ \ ?
# % ; @ &`, white space, control characters, a part of only dots). Any
other value is refused before the run and again before the call, so a
step reaches only the call of its function. The region is checked before
the call, also when it comes from `AWS_REGION`.

| Argument | Form |
|---|---|
| `region` (and `AWS_REGION`, checked before the call) | An AWS region, such as `eu-north-1` |
| `experiment_template_id`, `experiment_id` (AWS) | 1 to 64 letters, digits, `-` and `_` |
| `instance_id` | `i-` and 8 or 17 hexadecimal digits |
| `subscription` | A UUID |
| `resource_group` | 1 to 90 letters or digits of any script, `-`, `_`, `.`, `(` and `)`, not ending in `.` |
| `experiment_id` (Azure) | 1 to 260 letters or digits of any script, or ASCII punctuation but `< > % & : ? # / \ ; @`; not only dots |
| `project` | 6 to 30 lower case letters, digits and `-`, from a letter; a domain-scoped project as `example.com:my-project` |
| `zone` | 1 to 63 lower case letters, digits and `-`, from a letter, such as `us-central1-a` |
| `instance` | 1 to 63 lower case letters, digits and `-`, from a letter |

In an Azure name, a letter or a digit must be its own NFKC form, so a name
reads as it shows. These are refused: a full-width or circled character, a
ligature, a mark, a space, and a format character such as a zero-width
space or a direction mark.

## Probes

| Probe | Result | Arguments |
|---|---|---|
| `aws_fis_experiment_status` | A line such as `status of FIS experiment EXP123 (status: running)`. By template, the status of the newest experiment of the template; a template with no experiment fails the step. | `experiment_id` or `experiment_template_id` (one is required), `region` |
| `azure_chaos_status` | A line with the `provisioningState` of the experiment | `subscription`, `resource_group`, `experiment_id` (all required) |

## Credentials

Tumult reads credentials from environment variables only, not from an
instance profile. A missing variable fails the step before any call, and
the error names the variable.

| Cloud | Variables |
|---|---|
| AWS | `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, optional `AWS_SESSION_TOKEN` |
| Azure | `AZURE_ACCESS_TOKEN`, from `az account get-access-token --resource https://management.azure.com` |
| GCP | `GOOGLE_OAUTH_ACCESS_TOKEN`, or else `CLOUDSDK_AUTH_ACCESS_TOKEN`, from `gcloud auth print-access-token` |

`AWS_ENDPOINT_URL_FIS` and `AWS_ENDPOINT_URL_EC2` send the AWS calls to
another endpoint, such as a VPC endpoint.

## Example

```toon
title: The shop stays up while FIS stops part of the fleet

steady_state_hypothesis:
  title: The shop answers
  probes[1]:
    - name: shop-reachable
      activity_type: probe
      provider:
        type: native
        plugin: tumult-net
        function: reachable
        arguments:
          host: shop.example.com
          port: 443
      tolerance:
        type: exact
        value: true

method[2]:
  - name: start-the-fis-experiment
    activity_type: action
    provider:
      type: native
      plugin: tumult-cloud
      function: aws_fis_start_experiment
      arguments:
        experiment_template_id: EXTabc123EXAMPLE
        region: eu-north-1
    pause_after_s: 60.0
  - name: fis-experiment-runs
    activity_type: probe
    provider:
      type: native
      plugin: tumult-cloud
      function: aws_fis_experiment_status
      arguments:
        experiment_template_id: EXTabc123EXAMPLE
        region: eu-north-1
    tolerance:
      type: regex
      pattern: "status: (running|completed)"

rollbacks[1]:
  - name: stop-the-fis-experiment
    activity_type: action
    provider:
      type: native
      plugin: tumult-cloud
      function: aws_fis_stop_experiment
      arguments:
        experiment_template_id: EXTabc123EXAMPLE
        region: eu-north-1
```

The permissions each call needs and the API versions are in the
[crate README](https://github.com/mwigge/tumult/blob/main/tumult-cloud/README.md).
