---
title: See odd behaviour early
parent: Send telemetry
grand_parent: Guides
nav_order: 9
summary: "See which services behave in an odd way or will reach a limit, and read the missing test from a post-mortem"
---

# See odd behaviour early

A service often gets slow before it breaks. When Tumult is
[connected to your tool](../operate/connect-your-tools.md), it compares each
hour with the same hour of the weeks before. The page **Metrics** says
which service is not as usual, and which one will reach its limit. The page
**Alerts** names the test to run before that.

After an incident, Tumult reads your post-mortem with you and says which test
is missing.

```mermaid
flowchart TD
    accTitle: From numbers and a post-mortem to a test
    accDescr: The connector brings hourly numbers of each service. Tumult compares each hour with the same hour of the weeks before, and shows what is odd with a run of the same time beside it. It also forecasts seven days and compares them with the threshold of an SLO. A service that will reach it gets a test to run before that day. From a post-mortem, a table of words proposes a symptom, a person confirms it, and Tumult says which test is missing.
    C[Hourly numbers<br/>of your tool] --> U{Like the same hour<br/>of the weeks before?}
    U -->|no| O[Odd, with the runs<br/>of the same time]
    C --> F[Next 7 days,<br/>with a range]
    F --> L{Past the threshold<br/>of an SLO?}
    L -->|yes| R[Will reach its limit]
    R --> N[The test to run<br/>before that day]
    P[Post-mortem] --> W[Words propose<br/>a symptom]
    W --> H{A person says yes?}
    H -->|yes| M[The missing test]
```

## See it in the demo

Start [the demo](../get-started/other-ways-to-run.md#the-whole-platform-in-the-web-ui)
and open **Metrics**. You see three made-up services at once:

![The panel Odd behaviour and limits of the demo: one service will reach its limit, one answered slower than usual, and a note that the numbers are made up](../images/3.1.4/screenshots/odd-behaviour.png)

| Service | What the page says |
|---|---|
| `made-up-shop` | It answered slower than usual yesterday, from 14:00 to 17:00 UTC |
| `made-up-search` | It is expected to reach its limit of 500 ms within days |
| `made-up-mail` | Nothing. It is as usual, and only in the table of all series |

The **Overview** has one line about it, with a link:

![The line at the top of the Overview: a service is expected to reach its limit, and a link to Metrics](../images/3.2.0/screenshots/overview-attention.png)

- `tumultd` writes these numbers. No tool sent them, and the page says so.
- They count back from today, so they are the same on each day of the demo.
- The numbers of your own tools never mix with them.
- Only a demo has them. Your own server shows only what your tools sent.

## Turn it on

1. Add `metrics` to `read` in your
   [connectors file](../operate/connect-your-tools.md), and start `tumultd`
   again.
2. Wait. Tumult needs three weeks of hours to know what is usual. Until then
   the page says how many days are missing, and nothing else.
3. For a limit, make a latency [SLO](slo-define.md) of the whole service with
   a target of 99 % or more. Its threshold is the limit.

## How an hour is compared

Nothing here is predicted. Tumult compares what was measured with what was
measured before.

| Word | Meaning |
|---|---|
| Usual | The median of the same hour of the same weekday in the four weeks before. Three of them must be there |
| Off | How many times an hour is above or below the usual, less one. Twice as much and half as much are both 100 % |
| Spread | How far off a typical hour of the last seven days was: the median, and at least 3 % |
| Odd | More than 6 spreads off for two hours in a row, or more than 9 for one hour |

Numbers that stop coming are not odd. The page says how many series sent
nothing new for more than three hours. How the tool itself is doing is on the
page **Alerts**.

An hour in which Tumult tested the service never counts as usual. Faster
answers are not odd. Less traffic is.

### An example

It is Tuesday, 15:00. The slowest answers of `checkout` took 340 ms.

1. On the four Tuesdays before, this hour had 118, 121, 119 and 135 ms. The
   usual value is 120 ms.
2. 340 is 2.83 times 120, so the hour is 183 % off.
3. A typical hour of the last week was 8 % off. That is the spread.
4. 183 is 23 spreads. That is more than 9, so the hour is odd.

The page says:

```text
checkout answered slower than usual
340 ms, where 120 ms is usual at this hour of the week. A typical hour is about 8 % off.
```

A run of Tumult in the same hour is shown beside it. That is a time. It does
not say that the run was the cause.

## How often it is wrong

Measured on 300 made-up months with a known rhythm and known faults: two series
of 150 services, the last nine days of each month. In the rough months one
hour of a hundred has three times the noise.

| Fault | Found, calm months | Found, rough months |
|---|---|---|
| Answers take 1.5 times as long for 4 hours | 6 of 29 | 6 of 29 |
| Answers take twice as long for 3 hours | 36 of 40 | 35 of 40 |
| Answers take 3 times as long for 1 hour | 36 of 36 | 36 of 36 |
| Half of the traffic is gone for 3 hours | 28 of 29 | 28 of 29 |
| 70 % of the traffic is gone for 1 hour | 27 of 27 | 27 of 27 |
| Twice the traffic for 2 hours | 26 of 26 | 26 of 26 |
| **False alarms** | **2** | **19** |

For 50 services that is one false alarm in two weeks, or two in three days when
the numbers are rough. Small changes are missed on purpose. Your services have
another noise than these, so your numbers will differ.

## The next seven days

Tumult takes the slowest hour of each of the last 28 days and forecasts seven
days. This part is predicted, always by the
[built-in model](forecasting.md#the-two-models), also when
[Timestral](turn-on-timestral.md) is on. 21 whole days must be there.
Each value has a range that is made to hold 8 of 10 days.

| The page says | It means |
|---|---|
| is past its limit | The slowest hour of yesterday was past it |
| is expected to reach | The expected value is past it, around that day |
| can reach | Only the upper end of the range is. This is only in the table of all series |

### The test to run before that

Each service that **is expected to reach** its limit is also on the page
**Alerts**, in the panel **Expected in the next 7 days**, the soonest first.

<!-- Screenshot to come: docs/images/3.2.0/screenshots/alerts-expected.png, the panel Expected in the next 7 days on the page Alerts: which service is expected to reach its limit, and when. This one is made up for the demo, so it offers no test. -->

| The service | What the row offers |
|---|---|
| A registered experiment has it as its target | The test that an alert about [slow answers](alert-to-test.md#symptoms-and-tests) leads to: **See the test** |
| Such a test ran before | Its experiments, to run it again before that day |
| Tumult does not know it, or has no test for its kind | Why, and what to do |
| It is made up for the demo | No test: there is no real service |

Example: `orders-db` has an SLO of 475 ms and gets 10 ms slower each day. The row
says that it is expected to reach 475 ms around Wednesday, and offers to run a
slow query in it for a few seconds. So you see today whether it copes.

A forecast is not an alert. It starts no test, sends no message and opens no
incident. Tumult works it out each time you open the page, so it goes away by
itself when the numbers no longer say it.

### How sure a warning is

Measured on made-up numbers, 300 services of each kind:

| The service | Warned | Not warned |
|---|---|---|
| Gets slower, and will be twice as slow after two weeks | 206 | 94 |
| Stays as it is | **0 wrong warnings** | 300 |

- It is not measured on real numbers yet. Yours can differ.
- It misses about one of three. **No warning does not mean that all is well.**
- It cannot foresee a jump, such as the one after a bad release.
- A service without a [limit](#turn-it-on) is never in the panel.

## Read the cause from a post-mortem

Your post-mortem says what happened. Tumult proposes symptoms from its words, you
say which are true, and it names the test that is missing.

![The page of an incident after a read of its post-mortem: a proposed symptom with its sentence and the button Yes, that happened](../images/3.1.4/screenshots/incident-post-mortem.png)

1. Open **Incidents** and choose the incident. Link the **service** it was
   about, if it has no such link.
2. Go to **What went wrong, and the missing test**, and give it the text:

   | The incident is from | Do this |
   |---|---|
   | [PagerDuty or incident.io](../operate/incidents-of-your-tools.md#from-an-incident-to-a-test) | Press **Read the post-mortem**. Tumult has it already |
   | Anywhere else | Paste the text and press **Read the text** |
   | No text at all | Name a symptom yourself |

3. Tumult proposes up to five symptoms, each with its sentence. Press **Yes,
   that happened** where it is true. Nothing counts before that.
4. For each one the page says whether a run tested it since the incident, which
   test is missing, or why there is none.
5. Press **See the test**. It works as for a test from an
   [alert](alert-to-test.md), and nothing starts by itself.

| Question | Answer |
|---|---|
| Who reads the text? | A fixed table of words. No language model |
| What counts first? | The part under a title such as **Root cause** or **Trigger** |
| Does it know other words for the same? | "The disk was full" and "disk full" are the same. "Did not go down" is no proposal |
| Is my text kept? | No, and it is not logged. Tumult keeps the symptom, the words of its own table, who confirmed it and when. For a report to an authority it also keeps the SHA-256 of the text |
| Why is there no test? | It needs a registered experiment that has the service as its target, which tells Tumult how to reach it |
| A test ran before the incident was over? | The page links to its experiment, so you run it again |

Words can mislead: a proposal is a question, and you answer it.

## Next

- [See where a service is heading](see-where-a-service-is-heading.md): the same page
  shows a forecast of the next minutes to days, and what a test did to it
- [Connect Tumult to your tools](../operate/connect-your-tools.md)
- [From an alert to a test](alert-to-test.md): the same table of symptoms
- [Incident rows](dora-incidents.md): import an incident
- [Write a test](run-experiments.md)
