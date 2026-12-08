# CI gate templates

The gate turns a target's resilience evidence into a verdict a pipeline can
act on. Both templates call the daemon's `GET /api/gate/{target}` through
`tumult gate` and fail the job on a `fail` verdict (`--fail-on warn` also
fails on stale evidence or a failing experiment).

Prerequisites:

- A reachable `tumultd` (`TUMULT_DAEMON_URL`) and an API token with the
  `viewer` role (`TUMULT_DAEMON_TOKEN`); a token scoped to an environment
  can only gate that environment.
- A second API token, with the `operator` role (`TUMULT_CHANGE_TOKEN`), for
  the job `record-change`, which records each deploy as a change.
- The `tumult` binary on the runner (release archive or the published
  container image).

| File | Platform |
|---|---|
| `github-gate.yml` | GitHub Actions job to drop into a workflow |
| `gitlab-gate.yml` | GitLab CI job to `include:` |

The verdict rules are documented in `docs/guides/cli-reference.md` under
`tumult gate`.

`tumult perf <target>` is the companion step for performance: after a build
has been deployed and a load experiment run against it, it compares the
build's latency samples with the previous `service.version`'s and fails the
job on a `regressed` verdict, and by default also on an `inconclusive` one,
when there is not enough evidence (`--fail-on regressed` fails on
`regressed` only). Same daemon URL and token; see
`docs/guides/performance-regression.md`.

## Re-test after a change

Each template has two jobs:

| Job | Runs | What it does |
|---|---|---|
| `resilience-gate` | before the deploy | `tumult gate --retest fail`: fails while a change waits for its re-test |
| `record-change` | after the deploy | `tumult change record`: the version the deploy put live, with the commit |

A substantive change of a service of a critical or important function asks
for a DR or chaos test (DORA Art. 11(6)(a)). So the next release waits
until a test answered the last change. Set `TUMULT_GATE_RETEST` to `warn`
to show an open re-test without a failed job, or to `off` to leave it out.

`record-change` needs:

- the version the deploy put live in `TUMULT_SERVICE_VERSION`, the
  `service.version` the service reports: an output `service_version` of
  the GitHub job `deploy`, or a dotenv report of the GitLab job `deploy`;
- a token with the `operator` role in `TUMULT_CHANGE_TOKEN`, since the
  gate token is a viewer.

Rename `deploy` to the name of your deploy job. The gate target is the
`service.name` the change records. The steps are in
`docs/guides/retest-after-change.md`.
