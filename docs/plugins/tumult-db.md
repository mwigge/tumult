---
title: tumult-db
parent: Plugins
nav_order: 6
---

# tumult-db

Three script plugins that break and read a database: `tumult-db-postgres`,
`tumult-db-mysql` and `tumult-db-redis`. Each one drives the client tool of
its database, so that tool must be on the machine that runs Tumult.

```mermaid
flowchart LR
    accTitle: How the database plugins reach a database
    accDescr: Each plugin calls the client tool of its database over the network. psql reaches PostgreSQL, mysql reaches MySQL and redis-cli reaches Redis.
    tumult[tumult] --> psql[psql] --> pg[(PostgreSQL)]
    tumult --> mysql[mysql] --> my[(MySQL)]
    tumult --> rcli[redis-cli] --> redis[(Redis)]
```

## PostgreSQL

Arguments of every function that connects to the server: `pg_host`
(`localhost`), `pg_port` (`5432`), `pg_user` (`postgres`), `pg_password`
(empty; Tumult writes it to a temporary `.pgpass` file, not to the command
line). `restart-if-down` and `start-primary` reach only the container, so
they take no `pg_host` and no `pg_port`.

| Function | Kind | What it does | More arguments |
|---|---|---|---|
| `kill-connections` | action | Ends every connection to a database and prints how many | `pg_database` (required) |
| `lock-table` | action | Holds an exclusive lock on a table | `pg_database`, `pg_table` (required), `duration` in seconds (10) |
| `inject-latency` | action | Runs `pg_sleep` in the database | `pg_database` (required), `latency_ms` (100) |
| `exhaust-connections` | action | Opens idle connections and holds them. On the daemon or the MCP server it needs `tumult tools allow-function tumult-db-postgres/exhaust-connections` | `pg_database` (required), `connection_count` (50, at most 500), `duration` in seconds (30) |
| `connection-count` | probe | The number of connections | `pg_database` (optional: only that database) |
| `replication-lag` | probe | Replica lag in seconds, 0 on a primary | |
| `pool-utilization` | probe | JSON: `current_connections`, `max_connections`, `utilization_pct` | |
| `ready` | probe | `accepting connections` when the server takes connections (`pg_isready`) | `pg_database` (`postgres`) |
| `server-version` | probe | The text of `SELECT version();` | `pg_database` (`postgres`) |
| `query-scalar` | probe | The answer to one named question | `question` (required), `pg_database` (`postgres`), `pg_table` |
| `restart-if-down` | action | Restarts the container when the server does not answer | `container_id` (required), `pg_database` (`postgres`), `runtime` |

`kill-connections` also takes `only_idle` (`false`): with `true` it ends
only the idle connections. With `all: true` and `only_idle: true` it ends
the idle connections of every database, and takes no `pg_database`.

### A server in a container

`kill-connections`, `ready`, `server-version`, `query-scalar` and
`restart-if-down` take `container_id` (a container name) and `runtime`
(`docker` or `podman`, default `docker`). With `container_id` the client
runs inside that container, as `docker exec` does, and the step takes no
`pg_host`, `pg_port` or `pg_password`. The tool policy of a service judges
`container_id` and `pg_host` against its targets (see
[targets a service may reach](index.md#targets-a-service-may-reach)).

### Named questions

`query-scalar` asks one question from a fixed list. A step can not give
SQL.

| `question` | The answer |
|---|---|
| `select-one` | `1` when a query runs |
| `connection-count` | The number of connections to `pg_database` |
| `in-recovery` | `t` on a standby, `f` on a primary |
| `row-count` | The number of rows in `pg_table`: a name of letters, digits and `_`, or `schema.name`. Not a table of the system catalog |

```toon
- name: orders-table-is-there
  activity_type: probe
  provider:
    type: script
    plugin: tumult-db-postgres
    function: query-scalar
    arguments:
      container_id: demo-postgres
      pg_database: orders
      question: row-count
      pg_table: orders
  tolerance:
    type: regex
    pattern: "^[0-9]+$"
```

## PostgreSQL disaster recovery

These functions back up and restore a database, fail over to a standby,
and measure the data a run lost. They need `pg_dump`, `pg_restore` and
`psql` of PostgreSQL 13 or later on the machine that runs Tumult, of the
same major version as the server: `pg_dump` refuses a newer server, and a
newer `pg_dump` writes settings an older server refuses on restore. The
Tumult image has the client of PostgreSQL 16, the version of the demo.
`stop-primary` and `start-primary` also need `docker` or `podman`. Each
action prints one line of JSON with its times in epoch seconds.

```mermaid
flowchart LR
    accTitle: The disaster recovery steps of PostgreSQL
    accDescr: write-markers writes a marker to the primary, then the same time to a ledger file. backup writes the database to a file, and restore makes the database again from that file. The primary streams to the standby. stop-primary stops the primary and promote-replica makes the standby take writes. markers-lost compares the ledger with the markers left in the database.
    writer[write-markers] -->|marker| primary[(Primary)]
    writer -->|once the server has it| ledger[(Ledger file)]
    primary -->|backup| file[(Backup file)]
    file -->|restore| primary
    primary -->|streams to| standby[(Standby)]
    stop[stop-primary] -.->|stops| primary
    promote[promote-replica] -.->|promotes| standby
    ledger --> lost[markers-lost]
    standby --> lost
```

| Function | Kind | What it does | More arguments |
|---|---|---|---|
| `backup` | action | Writes the database to a file with `pg_dump -Fc`. Prints `path`, `size_bytes` and `finished_at`. A failed dump keeps an older file at the path. On the daemon or the MCP server it needs `tumult tools allow-function tumult-db-postgres/backup` | `pg_database`, `backup_path` (both required) |
| `restore` | action | Drops the database, makes it again and restores the file in one transaction. Prints `finished_at`. A file that is no archive drops nothing. On the daemon or the MCP server it needs `tumult tools allow-function tumult-db-postgres/restore --for <database>` | `pg_database`, `backup_path` (both required) |
| `drop-database` | action | Drops one database on purpose: the loss a test then restores from. Prints `dropped_at` | `pg_database`, `confirm: true` (both required), `force` (`false`) |
| `stop-primary` | action | Checks that the server is a primary, then stops its container. Prints `stopped_at` | `container_id` (required), `stop_mode` (`fast`, or `kill` for a crash), `runtime` (`docker`), `timeout` in seconds (10) |
| `start-primary` | action | Starts the container of the primary again: the rollback of `stop-primary` | `container_id` (required), `runtime` (`docker`) |
| `promote-replica` | action | Promotes the standby with `pg_promote()`, then checks that it takes writes. Prints `writable_at`, by the clock of the server | `timeout` in seconds (60) |
| `write-markers` | action | Writes a row to the table `tumult_markers` every interval. Once the server has the row, the same time goes to the ledger | `pg_database`, `ledger_path` (both required), `interval_ms` (1000), `duration` in seconds (10), `marker_count` (0, no limit) |
| `markers-lost` | probe | The newest ledger time minus the newest marker left: the seconds of data lost, 0 when nothing is lost. Fails when the database does not answer | `pg_database`, `ledger_path` (both required) |

`backup_path` and `ledger_path` name a file in the
[folder for files](index.md#files-of-a-step). To keep backups in another
folder, such as `/var/backups`, the operator sets `TUMULT_FILES_DIR`.

Only `stop-primary` has a rollback. Do not run `start-primary` after
`promote-replica`: two primaries would take writes. A promoted standby
cannot go back. Make the old primary a standby of the new one, with
`pg_rewind` or a new base backup. `backup` changes nothing, a newer backup
undoes `restore`, and `markers-lost` reads the markers of `write-markers`.

### The failover example of the demo

`examples/postgres-failover.toon` fails the demo database over for real.
`make demo-check` runs it in the demo, where `demo-postgres` streams to
the standby `demo-postgres-standby`. The check deletes the data of the
demo stack first.

```mermaid
sequenceDiagram
    accTitle: The RTO of the failover example
    accDescr: The probe reads the health of the demo app, which asks for the server that takes writes. stop-primary stops the primary and the reads fail, so the RTO clock starts. promote-replica promotes the standby, the app connects to it and the reads pass again, so the clock stops. write-markers writes to the new primary and markers-lost reads the writes back.
    participant probe as Probe of app health
    participant app as demo-app
    participant primary as demo-postgres
    participant standby as demo-postgres-standby
    probe->>app: 200, the primary takes writes
    Note over primary: stop-primary
    probe->>app: 503, the outage is seen: the RTO clock starts
    Note over standby: promote-replica
    app->>standby: connects to the server that takes writes
    probe->>app: 200, the clock stops
    Note over standby: write-markers, then markers-lost
```

What a run proves:

- **The fault lands.** A step reads the app until it answers 503.
- **The standby takes over.** `promote-replica` gives it its first write,
  and `markers-lost` reads back the markers written to it.
- **The clients follow.** The database address of the app names both
  servers and asks for the one that takes writes
  (`target_session_attrs=read-write`). The app reaches the standby without
  a restart. The standby comes first in the address: a lookup of the name
  of a stopped server can take seconds.
- **The RTO is measured.** It runs from the first read that failed to the
  read where the app was back. The run expects it within 30 s.

The run ends with a promoted standby and a stopped primary.
`make demo-check` makes the pair again before and after it. The
[demo README](https://github.com/mwigge/tumult/blob/main/demo/README.md#the-dr-examples-and-the-demo-gameday)
says how to do that by hand.

### The RPO example of the demo

`examples/postgres-restore-rpo.toon` loses the demo database and restores
it from a backup that is a few seconds old. It measures the RTO and the
RPO of the restore. `make demo-check` runs it in the demo.

```mermaid
sequenceDiagram
    accTitle: The RTO and the RPO of the restore example
    accDescr: write-markers writes markers to the orders database, backup writes it to a file, and write-markers writes for 4 more seconds. The database is dropped, the probes fail, and the RTO clock starts. restore makes the database again from the file. The app reads its orders again, the probes pass, and the clock stops. markers-lost prints the seconds of markers the backup did not hold: the RPO.
    participant probe as Probes of the steady state
    participant app as demo-app
    participant pg as demo-postgres
    participant file as Backup file
    Note over pg: write-markers, 3 markers
    pg->>file: backup
    Note over pg: write-markers, 4 more seconds
    Note over pg: the database is dropped
    probe->>app: no orders, and no markers to read: the RTO clock starts
    file->>pg: restore
    probe->>app: the orders, and the markers are read: the clock stops
    probe->>pg: markers-lost prints the seconds lost: the RPO
```

What a run proves:

- **The data is lost for real.** The writes after the backup are gone,
  and so are the orders the demo traffic placed after it.
- **The backup brings the database back.** `restore` makes the database
  again from the file, and the app reads its orders again without a
  restart.
- **The RPO is measured.** `markers-lost` prints the newest time in the
  ledger minus the newest marker left: the 4 seconds of writes after the
  backup and the time the backup took. In the demo that is 4 to 7 s. The
  run expects at most 10 s, its `rpo_target_s`.
- **The RTO is measured.** It runs from the first read that saw the
  outage to the read where the app read its orders and the markers again.
  The app reads no orders until the restore has ended. The run expects it
  within 30 s.

The journal holds the RPO in `objectives.rpo_measured_s` and the verdict
`rpo`. The lake has the run in the view `dr_tests`, and `GET /api/dr`
shows it under `demo-postgres`.

### Example: restore an older backup

The run writes markers, backs up, writes markers for 5 more seconds and
restores the backup. The markers of those 5 seconds are lost.

```toon
method[4]:
  - name: markers-before
    activity_type: action
    provider:
      type: script
      plugin: tumult-db-postgres
      function: write-markers
      arguments:
        pg_database: orders
        ledger_path: orders.ledger
        marker_count: 5
  - name: back-up
    activity_type: action
    provider:
      type: script
      plugin: tumult-db-postgres
      function: backup
      arguments:
        pg_database: orders
        backup_path: orders.dump
  - name: markers-after
    activity_type: action
    provider:
      type: script
      plugin: tumult-db-postgres
      function: write-markers
      arguments:
        pg_database: orders
        ledger_path: orders.ledger
        duration: 5
  - name: restore
    activity_type: action
    provider:
      type: script
      plugin: tumult-db-postgres
      function: restore
      arguments:
        pg_database: orders
        backup_path: orders.dump
```

### Example: lose the database

`drop-database` is the disaster of a restore test. It runs one fixed
statement, `DROP DATABASE <name>`, and takes no SQL of the step.

> **Warning:** the database and its data are gone. Run it only on a
> database you can restore, and restore it in the same run.

On the daemon or the MCP server, a run drops a database only when the
operator lists the function with that database:
`tumult tools allow-function tumult-db-postgres/drop-database --for orders`.
`restore` takes the same form. The CLI needs no entry.

| Argument | Type | Meaning | Example |
|---|---|---|---|
| `pg_database` | text, required | The database: a lower-case letter or `_`, then letters, digits and `_`, at most 63. Never `postgres`, `template0` or `template1` | `orders` |
| `confirm` | `true`, required | Says the step means to drop it. Any other value fails the step | `true` |
| `force` | true or false | `true` ends the sessions on it first, as `WITH (FORCE)` does. Default `false` | `true` |
| `pg_host`, `pg_port`, `pg_user`, `pg_password` | as above | The server | `db.internal` |

```toon
  - name: lose-the-database
    activity_type: action
    provider:
      type: script
      plugin: tumult-db-postgres
      function: drop-database
      arguments:
        pg_host: db.internal
        pg_database: orders
        confirm: true
        force: true
```

The output is one line:
`{"database":"orders","dropped_at":1700000000.250,"force":true}`.

### Example: read the data lost

`markers-lost` is a probe of the steady state. After the restore above it
prints about 5. With an `rpo` objective it measures the RPO of the run,
see [Objectives](../guides/objectives.md).

```toon
    - name: data-lost
      activity_type: probe
      provider:
        type: script
        plugin: tumult-db-postgres
        function: markers-lost
        arguments:
          pg_database: orders
          ledger_path: orders.ledger
      tolerance:
        type: number
```

### Example: fail over to the standby

The primary crashes and the standby takes over. `pg_host` names the
server each step talks to.

```toon
method[2]:
  - name: crash-the-primary
    activity_type: action
    provider:
      type: script
      plugin: tumult-db-postgres
      function: stop-primary
      arguments:
        pg_host: db-primary
        container_id: db-primary
        stop_mode: kill
  - name: promote-the-standby
    activity_type: action
    provider:
      type: script
      plugin: tumult-db-postgres
      function: promote-replica
      arguments:
        pg_host: db-standby
```

### Example: stop the primary and start it again

With no standby to promote, the rollback starts the primary again.

```toon
method[1]:
  - name: stop-the-primary
    activity_type: action
    provider:
      type: script
      plugin: tumult-db-postgres
      function: stop-primary
      arguments:
        pg_host: db-primary
        container_id: db-primary

rollbacks[1]:
  - name: start-the-primary
    activity_type: action
    provider:
      type: script
      plugin: tumult-db-postgres
      function: start-primary
      arguments:
        container_id: db-primary
```

## MySQL

Arguments of every function: `mysql_host` (`localhost`), `mysql_port`
(`3306`), `mysql_user` (`root`), `mysql_password` (empty).

`kill-connections` and `connection-count` also take `container_id` in place
of `mysql_host` and `mysql_port`: they run the `mysql` client inside that
container, so the machine that runs Tumult needs none. `runtime` is `docker`
(the default) or `podman`.

A newer MariaDB client, such as the one of Debian 13, Fedora or Arch Linux,
refuses a server whose certificate it can not check: `TLS/SSL error:
self-signed certificate`. The machine that runs Tumult decides that in a file
of the client, such as `/etc/mysql/conf.d/tumult.cnf`:

| You want | Put under `[client]` |
|---|---|
| The check, with the certificate of your own authority | `ssl-ca=/etc/ssl/my-ca.pem` |
| An encrypted connection with no check, as before | `ssl-verify-server-cert=0` |

The `tumult` image has the second one. Mount a file of your own over it for
the first.

| Function | Kind | What it does | More arguments |
|---|---|---|---|
| `kill-connections` | action | Kills the connections to a database and prints how many it killed | `mysql_database` (required), `only_idle` (false) |
| `lock-table` | action | Holds `LOCK TABLES ... WRITE` | `mysql_database`, `mysql_table` (required), `duration` in seconds (10) |
| `connection-count` | probe | The number of connections | |

## Redis

Arguments of every function: `redis_host` (`localhost`), `redis_port`
(`6379`), `redis_auth` (the password, empty).

| Function | Kind | What it does | More arguments |
|---|---|---|---|
| `flush-all` | action | Deletes every key in every database (`FLUSHALL`). It cannot be undone. On the daemon or the MCP server it needs `tumult tools allow-function tumult-db-redis/flush-all` | |
| `block-clients` | action | Pauses all clients (`CLIENT PAUSE`) | `duration` in milliseconds (5000) |
| `simulate-hang` | action | Makes Redis hang (`DEBUG SLEEP`) and returns within a second. Fails when Redis refuses it: Redis 7 needs `enable-debug-command` | `duration` in seconds (5) |
| `redis-ping` | probe | `PONG` when Redis answers | |
| `redis-info` | probe | JSON: `connected_clients`, `used_memory_bytes`, `ops_per_sec` and more. A reply without these fields fails the probe. | |
| `set-key` | action | Sets a key a test owns: its name starts with `tumult:` | `key` (required), `value` (required, up to 512 letters, digits, spaces and `_.:,=/+-`) |
| `delete-key` | action | Deletes a key that starts with `tumult:` | `key` (required) |
| `flush-db` | action | Deletes every key of one numbered database (`FLUSHDB`). On the daemon or the MCP server it needs `tumult tools allow-function tumult-db-redis/flush-db` | `redis_db` (1 to 255, required), `confirm` (`true`, required) |
| `get-key` | probe | The value of a key | `key` (required) |
| `key-exists` | probe | `1` when the key is there, else `0` | `key` (required) |
| `dbsize` | probe | The number of keys in the database | |

`set-key`, `delete-key`, `flush-db`, `get-key`, `key-exists`, `dbsize` and
`redis-ping` also take `redis_db` (the database number, 0 when not given),
`container_id` and `runtime` (`docker` or `podman`). With `container_id` the client runs
inside that container and the step takes no `redis_host`, `redis_port` or
`redis_auth`.

`flush-db` never empties database 0, the one most apps use, and it needs
`confirm: true`. A test keeps its keys in a database of its own. To empty
every database, `flush-all` is there, and it says so in its name.

`simulate-failover` is the old name of `simulate-hang`. It still runs, and
it writes a warning to the step: Redis hangs, nothing fails over. It takes
the arguments of `simulate-hang`, and its host is judged the same way. Use
`simulate-hang`.

## Example

```toon
title: The app survives a full connection pool

steady_state_hypothesis:
  title: The pool has room
  probes[1]:
    - name: connections
      activity_type: probe
      provider:
        type: script
        plugin: tumult-db-postgres
        function: connection-count
        arguments:
          pg_database: myapp
      tolerance:
        type: range
        from: 0.0
        to: 80.0

method[1]:
  - name: fill-the-pool
    activity_type: action
    provider:
      type: script
      plugin: tumult-db-postgres
      function: exhaust-connections
      arguments:
        pg_database: myapp
        connection_count: 80
        duration: 30
      timeout_s: 60.0
```

The step holds the connections for 30 seconds, then lets them go. The
steady state is checked again after that.
