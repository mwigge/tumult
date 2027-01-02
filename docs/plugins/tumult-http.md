---
title: tumult-http and tumult-hold
parent: Plugins
nav_order: 17
---

# tumult-http and tumult-hold

Call a URL, send a control call, wait for a state, or just wait. These
two native tools are inside the `tumult` binary. A step that only makes an
HTTP call or waits needs no `curl`, no `sh` and no `sleep`, so the tool
policy has nothing to allow.

```mermaid
flowchart LR
    accTitle: How an HTTP step reaches its host
    accDescr: The judge reads the URL of the step before the run. When the step starts, tumult-http looks the host up once, judges every address, and connects only to an address it judged.
    step[HTTP step] --> judge{Host rules}
    judge -->|refused| stop[Refused before the run]
    judge -->|cleared| lookup[Look up the host once]
    lookup --> addresses{Every address allowed?}
    addresses -->|no| refused[Step refused]
    addresses -->|yes| connect[Connect to a judged address]
```

## tumult-http

| Function | Kind | What it does |
|---|---|---|
| `check` | probe | One request. It passes on the expected status and the body rules |
| `send` | action | One request with a method, headers and a body, such as a control call of a lab |
| `wait_until` | probe | Repeats `check` until it passes or its deadline ends |
| `sample` | probe | Sends 2 to 20 requests one after another and gives their times |

### Where a request looks from

| The last part of the path | The check looks from |
|---|---|
| `health`, `healthz`, `ready`, `readyz`, `live`, `livez` or `metrics` | Told (grey box): the service speaks about itself |
| Any other | Outside (black box): what a user asks for |

A test that asks only `/health` does not show what a user gets:
[add an outside check](../guides/add-an-outside-check.md). To say it yourself, such
as for a Prometheus server, write [`layer`](../guides/experiment-format.md#where-a-probe-looks-from)
in the step.

### Arguments of check and send

| Argument | Type | Meaning | Example |
|---|---|---|---|
| `url` | text, required | An `http` or `https` URL with `://` after the scheme, without a user or password | `http://shop.test/health` |
| `method` | text | `GET`, `HEAD`, `POST`, `PUT`, `PATCH`, `DELETE` or `OPTIONS`. `check` uses `GET`, `send` uses `POST` | `PUT` |
| `headers` | object of text | Request headers, name to value. A name is an HTTP token: letters, digits and a few signs such as `-` and `_`. Not `Host`, `Content-Length`, `Transfer-Encoding`, `Connection`, `Upgrade`, `TE`, `Trailer`, `Keep-Alive` or a `Proxy-` header: the client sets those | `authorization: "Bearer ${secrets.api.key}"` |
| `body` | text | The request body as text | `reset` |
| `json` | any JSON value | The request body as JSON. It sets `content-type: application/json`. Not with `body` | `delay_ms: 300` |
| `expect_status` | number, text or list | The status that passes. Default `"2xx"` | `expect_status[2]: 200,404` |
| `body_contains` | text | The body must hold this text | `ready` |
| `body_regex` | text | The first 64 KiB of the body must match this regular expression. At most 1024 bytes, and at most 4096 bytes compiled | `"version\":\"3\\."` |
| `json_pointer` | text | A JSON pointer into the body. Goes with `json_equals` | `/status` |
| `json_equals` | any JSON value | The value at `json_pointer` must equal this | `up` |
| `response_headers` | list of text | The response headers the output shows. No other header is shown | `response_headers[1]: x-version` |
| `follow_redirects` | true or false | Follow up to 5 redirects. Default `false` | `true` |
| `timeout_s` | number | Seconds for the whole request. Default 10, at most 60 | `5` |
| `pad_path` | whole number | Adds this many digits `9` to the end of the path, to ask with a far too long URL. Default 0, at most 60000. Not for `wait_until` | `60000` |

### Extra arguments of wait_until

| Argument | Type | Meaning | Example |
|---|---|---|---|
| `interval_s` | number | Seconds between two checks. Default 1, at least 0.5, at most 60 | `0.5` |
| `deadline_s` | number | Seconds to wait in all. Default 30, at most 900 | `120` |

| Limit of one step | Most |
|---|---|
| Checks of `wait_until` | About 1800: 900 seconds, one check each 0.5 seconds |
| Requests of one check | 6, with `follow_redirects`: the request and 5 redirects |
| Requests of one `wait_until` | About 10800, with `follow_redirects` |

A value out of its bounds fails the step. It is never cut or raised to
fit. An argument the function does not take is refused too.
`tumult validate` names it and lists what the function takes. A step that
starts with one fails, and that error counts such arguments and does not
name them. A placeholder such as
`${secrets.api.key}` may stand in a value, never in `function` or in the
name of an argument: the tool policy refuses such a step before the run.

### Output

The output is one JSON object: the host and port, the status, the time in
milliseconds, and at most 4096 bytes of the body. Tumult reads at most
1 MiB of a body; `body_contains` and `json_pointer` judge that part, and
`body_regex` its first 64 KiB. The rules end within `timeout_s` of `check`
and `send` and within `deadline_s` of `wait_until`.

| Body rule | What it reads | Why its time is bounded |
|---|---|---|
| `body_contains` | Up to 1 MiB | A text search takes time in step with the body |
| `json_pointer` | Up to 1 MiB | A JSON parse takes time in step with the body, at most 128 levels deep |
| `body_regex` | Up to 64 KiB | A match takes time in step with the body times the compiled pattern, and both are capped. The worst pattern found takes about 0.1 s |

The tool policy refuses a `body_regex` over its limits before the run,
and a header name that is not valid. A `body_regex` with a placeholder is
judged when the step runs.
`body_truncated` says whether the body was cut. `wait_until` adds
`attempts`.

```json
{"host":"127.0.0.1","port":18080,"status":200,"time_ms":5,"body":"ready","body_truncated":false}
```

### sample

`sample` asks a URL a few times and says how fast and how well it
answered: the minimum, p50, p95 and maximum time, and how many answers
had an expected status. p50 and p95 are nearest rank: the time at rank
`ceil(count x 0.95)` of the sorted times. For 8 requests, p95 is the
slowest one.

| Argument | Type | Meaning | Example |
|---|---|---|---|
| `url` | text, required | As `check` has it, with the same host rules | `http://shop.test/work` |
| `expect_status` | number, text or list | The status that counts as expected. Default `"2xx"` | `200` |
| `timeout_s` | number | Seconds for one request. Default 10, at most 60 | `2` |
| `count` | whole number | Requests to send. Default 8, from 2 to 20 | `8` |
| `gap_ms` | whole number | Milliseconds between two requests. Default 100, from 50 to 1000 | `80` |

A request that fails, or has a status that is not expected, is counted
and the sample goes on: the step passes. Its time counts up to the
failure. Judge the output with a tolerance, such as a regex on
`"expected":8`. A refused host fails the step at once.

`sample` is not a load tool. One step sends at most 20 requests, one at a
time, and ends within 20 x (1 s + `timeout_s`). To put load on a target,
use a `load:` block.

```json
{"host":"shop.test","port":80,"count":8,"expected":8,"min_ms":3.1,"p50_ms":4.2,"p95_ms":31.4,"max_ms":31.4,"last_status":200}
```

A failed step says why in fixed words, such as
`the response status 503 is not the expected 2xx`. It never shows the
URL, a header or the body.

## tumult-hold

| Function | Kind | What it does |
|---|---|---|
| `hold` | action | Waits, and stops at once when the run is stopped |
| `noop` | action or probe | Gives back its text and starts nothing |

| Argument | Type | Meaning | Example |
|---|---|---|---|
| `seconds` | number, required | How long `hold` waits. More than 0, at most 3600 | `30` |
| `text` | text, required | What `noop` gives back. One line of 1 to 200 characters | `ready` |

The output is `{"held_s":30.0}` for `seconds: 30`.

A var fills a value as text. `seconds: "${hold_s}"` works when the var
is a plain number such as `30` or `0.5`.

`noop` holds a place: a probe that says a target is ready before a real
check exists, or a step of a template that you fill in later. It runs no
program, so the tool policy has nothing to allow.

```toon
- name: target-is-ready
  activity_type: probe
  provider:
    type: native
    plugin: tumult-hold
    function: noop
    arguments:
      text: ready
  tolerance:
    type: exact
    value: ready
```

`pause_before_s` and `pause_after_s` wait around a step that does
something else. Use `hold` for a wait that is a step of its own: it shows
in the journal with its time, and a stop of the run ends it at once.

## Example

```toon
title: The shop comes back after a slow spell
description: Slow the shop through its lab control, hold, then wait until it is back

steady_state_hypothesis:
  title: The shop answers
  probes[1]:
    - name: shop-is-up
      activity_type: probe
      provider:
        type: native
        plugin: tumult-http
        function: check
        arguments:
          url: "http://127.0.0.1:18080/health"
          body_contains: ready

method[3]:
  - name: slow-the-shop
    activity_type: action
    provider:
      type: native
      plugin: tumult-http
      function: send
      arguments:
        url: "http://127.0.0.1:18080/lab/fault"
        json:
          delay_ms: 300
  - name: let-it-settle
    activity_type: action
    provider:
      type: native
      plugin: tumult-hold
      function: hold
      arguments:
        seconds: 10
  - name: shop-is-back
    activity_type: action
    provider:
      type: native
      plugin: tumult-http
      function: wait_until
      arguments:
        url: "http://127.0.0.1:18080/health"
        body_contains: ready
        interval_s: 1
        deadline_s: 60

rollbacks[0]:
```

The journal of a run of it, trimmed to the outputs of the method:

```text
slow-the-shop   {"host":"127.0.0.1","port":18080,"status":202,"time_ms":5,"body":"accepted","body_truncated":false}
let-it-settle   {"held_s":10.0}
shop-is-back    {"host":"127.0.0.1","port":18080,"status":200,"time_ms":5,"body":"ready","body_truncated":false}
```

## Where a request may go

The tool policy judges each request before the run, with every other step,
and again when the step starts. When the step starts, `tumult-http` looks
the host up once, judges every address, and connects only to an address
it judged. One refused address refuses the request.

| Request | On the CLI | On the daemon and MCP |
|---|---|---|
| No secret and no configuration value of type env | Any host | Only a host in `http_hosts` |
| Carries a secret or a configuration value of type env, in its URL, a header or its body | Only a host in `http_hosts` | Only a host in `http_hosts` |
| Link-local or cloud metadata address, or a name that resolves to one | Refused | Refused |
| Loopback, unspecified or site-local address, or a name that resolves to one | Allowed, but refused under a wildcard entry | Refused |
| A host of an exact entry of `http_hosts` | Allowed at any address | Allowed at any address |
| A name under a wildcard entry of `http_hosts` | The two rules above hold | The two rules above hold |

| Address rule | Addresses |
|---|---|
| Link-local and metadata | `169.254.0.0/16`, `fe80::/10`, `fd00:ec2::254`, `100.100.100.200`, `192.0.0.192`, `168.63.129.16` |
| Loopback, unspecified, site-local | `127.0.0.0/8`, `::1`, `0.0.0.0/8`, `::`, `fec0::/10` |

An address in any form counts as that address: decimal, hex, octal, or
an IPv6 address that holds an IPv4 address (mapped, compatible, SIIT,
NAT64 at `64:ff9b::/96` and `64:ff9b:1::/48`, 6to4 and the two addresses
of Teredo). An operator's own NAT64 prefix cannot be recognised: an address under
it is judged as the IPv6 address it is. Private ranges such as `10.0.0.0/8`
and `fc00::/7` have no rule of their own. Tumult knows which steps carry a
secret from where each value of the run comes from, not by a search for
the value.

A refusal for a host that is not listed ends with how an admin allows it:
`tumult tools allow-host <host>`.

A redirect is not followed unless the step sets `follow_redirects`. Then
each hop is judged as a request of its own, and a request that carries a
secret never follows a redirect to another host, port or scheme. When such
a redirect is followed, the headers `Authorization`, `Cookie` and
`Proxy-Authorization` that you typed into the step stay behind. The other
headers and the body go along, so give a key in another header, such as
`X-Api-Key`, as a [secret](../guides/experiment-format.md).

An admin adds a host to `http_hosts` of the tool policy:

```bash
tumult tools allow-host api.shop.test
tumult tools allow-host "*.lab.test:8443"
```

| Entry | Holds |
|---|---|
| `api.shop.test` | That name, at every port |
| `api.shop.test:8443` | That name at port 8443 only |
| `*.lab.test` | Every name that ends in `.lab.test`, not `lab.test` itself. A wildcard needs two labels after `*.`: `*.com` is refused |
| `10.0.0.5:80` | That IPv4 address at port 80 |
| `[2001:db8::1]` | That IPv6 address, at every port |

Take care with two kinds of entry:

- A wildcard entry trusts everyone who can add a name under that zone. A
  secret may go to each such name, so list an exact host where you can.
  A wildcard never lets a step reach a metadata or loopback address.
- A listed host that echoes the request, such as a test server that sends
  back its headers, gives a server value back in the output of the step,
  and so in the journal. List only hosts that do not echo.

The journal records the host, port and status of each request. It never
records a header or a body of the request.
