---
title: Server values
parent: Security
nav_order: 5
summary: "What a run on the daemon or MCP may read of its host, and where such a value may land"
---

# Server values

A run you send to the daemon or the MCP server runs on a host you may not
own. This page shows what it may read there (a variable, a secret file),
and where such a value may land in a step.

![A value of the server: where it comes from and where it may land](../images/3.0/diagrams/flow-server-values.svg)

## What a run may read

| Source | Written in the experiment | Read on a service only when | Read on the CLI |
|---|---|---|---|
| A variable of the service | `type: env` with its `key` | `env_names` lists its exact name | Always: your own environment |
| A secret file | `type: file` with its `path` | The file is in a folder of `secret_sources` | Always: your own files |
| A variable of Tumult | `step_env` of the tool policy | The admin lists it | The admin lists it |

Without a list, a service reads none. A variable of Tumult or of its
services is never read: a `TUMULT_*`, `TUMULTD_*` or `KRONIKA_*` name but
`TUMULT_ENVIRONMENT`, and a header, a key or a certificate file of the
OTLP export.

### A secret file

| Rule | Value |
|---|---|
| Kind | A regular file with one name |
| Place | Its real path lies in a listed folder; a link leads only to a place in that folder |
| Owner | Root or the user of the service, for the file and each folder from the listed folder down |
| Mode | The group and others may not write it |
| Size | At most 64 KiB |
| Text | The last line ending is left out |

A file that breaks a rule is not read. The caller learns only that the file
can not be read; the log of the service says why.

## Where a value may land

A value of the server may fill only these two places of a step:

| Place | Example | Taken |
|---|---|---|
| The value of a step argument | `password: "${secrets.db.password}"` | Yes |
| The value of a step `env` entry | `PGHOST: "${config.db_host}"` | Yes |
| The title, a name or an id | `name: "kill ${config.db_host}"` | No |
| A tolerance or a label selector | `tolerance: "${config.expected}"` | No |
| The key of an argument | `"${config.arg}": 1` | No |
| The text of a `noop` step | `text: "${secrets.db.password}"` | No |
| The URL or body of an HTTP step to a host not in `http_hosts` | `url: "https://${config.host}/"` | No, also on the CLI |

The check fills the experiment the way the run does and looks where each
value lands, before the run. A refused place is named with its
placeholder, never its value.

## Worked example

The experiment reads the host of the shop from a variable, and a token from
a secret file. Both land in the arguments of one HTTP step:

```toon
title: The shop answers with a token
configuration:
  shop_host:
    type: env
    key: SHOP_HOST
secrets:
  api:
    token:
      type: file
      path: /run/secrets/api/token
method[1]:
  - name: shop-health
    activity_type: probe
    provider:
      type: native
      plugin: tumult-http
      function: check
      arguments:
        url: "http://${config.shop_host}:8080/health"
        headers:
          authorization: "Bearer ${secrets.api.token}"
        timeout_s: 5
```

The policy of the MCP server lists the host and the secret folder, but not
the variable. The run is refused before its first step:

```text
1 value of this server is refused for the run:
  configuration 'shop_host' (variable SHOP_HOST): this server reads a variable only if its tool policy lists it under env_names
An admin lists a variable with: tumult tools allow-env <NAME>
```

A copy that also puts the host in the name of the step gets one more line:

```text
  the field method[0].name (${config.shop_host}): on this server a value of the server may fill only the value of a step argument or of a step env entry
```

With the variable listed, the policy is:

```toon
http_hosts[1]: "shop.internal:8080"
secret_sources[1]: /run/secrets/api
env_names[1]: SHOP_HOST
```

The run starts. Its journal holds the digest of the policy file and names
what the run read:

```json
"tool_policy": {
  "host_variables": ["SHOP_HOST"],
  "secret_files": ["/run/secrets/api/token"]
}
```

## What to assume about a value you list

| You list | Assume |
|---|---|
| A variable under `env_names` | Every caller who may submit runs can put its value in a step |
| A folder under `secret_sources` | Every caller who may submit runs can put each file in it in a step |
| Any of them | A step can print the value, and the output of a step is in the journal |
| A variable under `step_env` | Every step of every run gets it, and the rights it gives |

The journal names each variable and secret file a run read, and each
`step_env` variable its steps got. It never holds a value.

## Next

- [Variables and secrets](../guides/variables-and-secrets.md): the
  placeholders and how the CLI fills them
- [The tool policy file](tool-policy-file.md#env_names)
