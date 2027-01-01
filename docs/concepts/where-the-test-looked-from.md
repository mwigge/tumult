---
title: Where did the test look from?
parent: Concepts
nav_order: 4.5
summary: "Outside, Told and Inside: three places to look at a service, and why a good health page is not enough"
---

# Where did the test look from?

You want to know if a café works. There are three ways:

| You | In the café | With a service | Word in Tumult |
|---|---|---|---|
| Use it | Order a coffee and taste it | Ask for a page, as a user does | **Outside** |
| Believe what it says | Read the sign "Open" on the door | Ask `/health`, read logs and metrics | **Told** |
| Watch it work | Stand in the kitchen | Follow a request through its code, in its traces | **Inside** |

The sign can say "Open" while the coffee machine is broken. In the same way,
`/health` can say "ok" while no user gets a page. **So a good test orders a
coffee: it has a check from Outside.**

```mermaid
flowchart TD
    accTitle: The three places a test can look from, as a C4 context view
    accDescr: A user asks the shop for a page. Tumult can look at the shop in three ways. Outside, it asks for the same page as the user. Told, it reads what the shop says about itself, such as its health page, logs and metrics. Inside, it reads the traces of the code of the shop.
    user["<b>User</b><br/>[person]"]
    tumult["<b>Tumult</b><br/>[system]"]
    subgraph shop["The shop [your service]"]
        page["<b>Its pages</b><br/>/orders"]
        says["<b>What it says</b><br/>/health, logs,<br/>metrics"]
        code["<b>Its code</b><br/>traces"]
    end
    user --> page
    tumult -->|Outside| page
    tumult -->|Told| says
    tumult -->|Inside| code
```

No place is better than the others. Outside says *that* the coffee is bad. Told
and Inside say *why*.

## The names in files

Books on testing call these places boxes. You write the colour in a file, and
the pages show the word.

| On the page | In a file | Name in books |
|---|---|---|
| Outside | `black` | Black box |
| Told | `grey` | Grey box |
| Inside | `white` | White box |
| Nothing | `none` | The step looks at no service, such as a wait |

Some books put metrics and logs under white box. In Tumult they are Told,
because the service wrote them about itself.

## Which checks are which

Each bundled check knows its place, so most files say nothing about it.

| Outside | Told |
|---|---|
| `tumult-http` on a page, such as `/orders` | `tumult-http` on `/health`, `/ready`, `/live` or `/metrics` |
| A load test | The state of a container, pod or process |
| A login or a query to a database | The count of connections, the replication lag |
| A ping, a DNS lookup | CPU, memory and disk in use |

- No bundled check is Inside. Tumult reads that place from the traces your
  services [send](../guides/send-telemetry.md).
- `tumult discover --plugin tumult-db-redis` says it for each check of a plugin.
  For the script plugins it is also in the fault catalog on **Author**, under
  **Looks from**.
- A fault has no place to look from: it acts. The page of a run says what it
  **acts on**, such as a container.

<!-- Screenshot to come: docs/images/3.2.0/screenshots/author-looks-from.png, the fault catalog with the column Looks from: Outside or Told for each check, and a line for a fault. -->

## Checked or recorded

Each run and each service has one of these signs for each place:

| Sign | It means | Do something? |
|---|---|---|
| ✓ checked | A check of a test read it, so it could fail the test | No |
| ● recorded | Your service sent it, and no check read it | Only if it should fail the test |
| none | There is nothing | Often no. See the two gaps below |
| ▲ stale | The last check is older than 30 days | Run the test again |
| ? not said | Tumult cannot know what your own script looks at | [Say it in the step](../guides/add-an-outside-check.md#your-own-script) |
| ? not recorded | The run is older than Tumult 3.2.0, or its journal is not there | Run the test again |
| × gap | It is missing, and you should add it | Yes |

"Not said" and "not recorded" are no gap: nobody knows what was looked at.

<!-- Screenshot to come: docs/images/3.2.0/screenshots/run-looked-at.png, the panel What this test looked at on the page of a run: Outside and Told are checked, and what the test acted on. -->

## The two gaps

Tumult looks at the last 30 days. Only two things are a gap:

| Gap | In the café | What to do |
|---|---|---|
| **Nobody looked from outside.** Tests ran, and none used the service as a user does | You only read the sign | [Add an outside check](../guides/add-an-outside-check.md) |
| **It failed and nothing says why.** No check, metric, log or trace of the service is there | The coffee was bad, and nobody saw the kitchen | [Send telemetry](../guides/send-telemetry.md), or add a check of its status |

Everything else may stay empty. A database you bought never shows its code. And a
gap changes no score: three signs are no goal.

## Where you see it

| Page | What it shows |
|---|---|
| [A run or an experiment](../guides/read-the-evidence.md#what-the-test-looked-at) | What this test looked at |
| [Resilience](../guides/read-the-evidence.md#from-where-each-service-was-looked-at), **By layer** | Each service, and its gaps |
| [Star Map](../guides/star-map.md#from-where-a-service-was-seen), lens **Layers** | `O`, `T` and `I` before each name |
| [HTML report](../guides/cli-reference.md#tumult-report) | The checks only. It does not know what was recorded |

<!-- Screenshot to come: docs/images/3.2.0/screenshots/resilience-by-layer.png, the table By layer on Resilience: a row for each service with Outside, Told and Inside, and below it what to do about each gap. -->

## One limit

**A check counts for the service that the test names as its target**, also when
the check asks another service. In the demo, the test of `demo-agent` asks the
shop, `demo-app`, for its orders. So `demo-agent` shows ✓ checked from Outside,
although nobody used the agent itself.

Name the service you ask as the `target` of the test.

## Next

[Add an outside check](../guides/add-an-outside-check.md): in the demo, one test
passes while the shop sells nothing. Then you add one check, and it fails.
