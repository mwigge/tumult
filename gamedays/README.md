# GameDays

A worked GameDay campaign against PostgreSQL, runnable end to end.

- `pg-*.toon` — the four fault experiments: connection kill, container
  pause, CPU stress, memory stress.
- `q2-postgres-resilience.gameday.toon` — the campaign definition: runs all
  four under shared k6 load and maps results to DORA/NIS2 requirements.
- `q2-postgres-resilience.gameday.journal.toon` — a recorded journal from a
  real campaign run, kept as a reference output.
- `expectations.json` says what the journals of a proof run must hold, for
  each experiment and for the campaign.

Run it with `tumult gameday run gamedays/q2-postgres-resilience.gameday.toon --force`
(CLI; `--force` replaces the recorded journal next to it) or from the
**GameDays** page of the web UI.

In `scripts/gameday-demo.sh` an agent asks for the four experiments one by one
over MCP, and you approve each. It starts the targets, a daemon and an MCP
server of its own.

The CLI stores each run of the campaign as `tumult run` stores a run: in
the local lake, or in the daemon that `TUMULT_DAEMON_URL` names. Then it
stores the campaign the same way, so the **GameDays** page shows it with
its score, its medal and the source CLI. Add `--no-ingest` to store none.
See [tumult gameday](../docs/guides/cli-reference.md#tumult-gameday).
