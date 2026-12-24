# Changelog

All notable changes to the Tumult project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/).

## [Unreleased]

### Added

- MCP: an agent suggests and drafts experiments. `tumult_suggest_experiments` gives candidates, each with its reasons and what a caller may set. `tumult_draft_experiment` keeps a draft of one, by its id, with only how hard and how long the fault acts. A draft runs nothing: a person reads it, and the run goes through the dry run and the approval as any other. `tumult_dry_run` and `tumult_submit_run` take its id as `draft`, and a `version`; without one they take the version asked for last, and the dry run says which it was. See [From a question to a lesson](docs/guides/ai-agents.md).
- `GET /api/candidates`, `POST /api/drafts` and `GET /api/drafts/{id}`, with `version` for one version, and the page of a draft in Krönika: its text, who drafted it with which client, why, its versions and its runs. New run picks it. Who does not see the environment of a draft gets a 404. A user keeps at most 50 versions in 24 hours, of 64 kB each.
- `tumult_backlog` and `GET /api/backlog` say what came of each draft: its runs, the risks they left open and the re-test. They find it from the draft, the candidate, the run, the risk or the target. A run names its draft too.
- `tumult_draft_text` writes a text to finish and keeps nothing: a plan of a DR test, a GameDay made of drafts, or the evidence of a DORA article with the ids and digests of the runs. It signs off, verifies and attaches nothing.
- The generator gives a load candidate: the busiest minute of a service in the telemetry, as an `oha` load that keeps to the rate of that minute.
- The prompt `run-and-follow`: an agent asks for a run, follows it and tells what it found.
- The lake keeps the drafts of experiments in `experiment_drafts` (schema v37). An older lake is upgraded at the start.
- `max_rps` of a load, 1 to 10000: the most requests a second of all users together. k6 gets it as `--rps`, oha as `-q`. `tumult run --dry-run` and the plan of a dry run show it.
- The MCP server has a setting for its workspace, the one folder its tools read and write files in: `--workspace`, else `TUMULT_MCP_WORKSPACE`, else the folder the server starts in. A path that is not a folder stops the start.
- The MCP server speaks revision 2026-07-28 of the standard beside 2025-11-25 and the older ones, over stdio and over HTTP. A client of 2026-07-28 needs no handshake and no session, and `server/discover` tells it what the server offers. Each result says how long the client may keep it.
- `TUMULT_MCP_ALLOWED_HOSTS` names more hosts the MCP server answers to over HTTP. The compose files and the Kubernetes file name the hosts their own clients use. See [Host names](docs/guides/mcp-guide.md#host-names).
- The span of a tool call over MCP joins the trace of a caller that sends a `traceparent`, in the `_meta` of the call or as a header.
- CI and `make precommit` run the official conformance suite of the MCP standard against `tumult-mcp`, for both revisions.
- Docs: a lake column reference, `docs/reference/lake/`: every column of every table and view of the lake, with its type, whether it can be empty, what it means and an example. The column and type cells are made from the kept catalog of a fresh lake.
- CI: `scripts/check-lake-docs.py` fails when a table, view or column of the lake is missing from the column reference, when the reference names one the schema lacks, or when a type differs.
- Docs: how data gets in and out of the lake, on one diagram and one table, in [The lake and its upgrades](docs/operate/lake.md#how-data-gets-in-and-out).
- `tumult tools allow-step <experiment> <activity>` writes the exact entry of one process step to the tool policy file: its program, its arguments and its environment, as the run fills them in. For an SSH command it writes the host, the user, the port, the command, the key file and the host key check. `--var` gives the values, `--reason` says why, and `--policy` names the file. A step that holds a secret in its command is refused: the policy file never keeps a secret. A value from the environment or `--var` goes into the file only when `--store-values-in-clear` names it (`config.<key>` or the name of the var); the refusal says where each value comes from and who can read the file. A file it writes again keeps its mode and its owner; it never makes a file in the home of another user.
- `tumultd serve --tool-policy <file>`, else `TUMULT_TOOL_POLICY`, names the tool policy file of the operator. `/etc/tumult/tools.toon` comes first.
- `tumult mcp serve --tool-policy <file>` and `tumult-mcp --tool-policy <file>`, else `TUMULT_TOOL_POLICY`, name the tool policy file of the operator of the MCP server. `/etc/tumult/tools.toon` comes first. A tool call can not name a file.
- `tumult tools allow-plugin <folder>` lets a script plugin of your own run: it writes the folder and the digest of its tree to the tool policy file, under the same lock, temp file, owner and mode rules as `allow-step`. `--reason` says why, and `--policy` names the file. A tree with a link, a device or a FIFO is refused. So is a folder that another user could change: the folder, a file or folder in it, or a folder above it on its real path that the group or others may write, or that another user than root or you owns. The message names the path and what to change.
- The journal records each script plugin a run uses, with its origin (bundled, or admin folder) and the digest of its tree, next to the digest of the tool policy. The CLI adds the folder; the daemon and MCP name a plugin of your own by its name and digest, and keep the folder in the log of the service. A journal imported into the daemon keeps the origin and digest, not the folder.
- `tumult discover`, the discover tool of MCP and the fault catalog of the API and of MCP show where each script plugin comes from and the digest of its tree.
- `tumult tools allow-env <NAME>`, `tumult tools allow-secret-folder <folder>` and `tumult tools allow-step-env <NAME>` write the new lists `env_names`, `secret_sources` and `step_env` of the tool policy, with the lock, temp file, owner and mode rules of `allow-step`.
- The journal names the variables and the secret files a run read, and the `step_env` variables its steps got. It never holds a value.
- `tumult-http`, a native tool: `check` makes one request and passes on the expected status and body rules, `send` makes a control call with a method, headers and a body, and `wait_until` repeats a check until it passes. A step that only calls a URL needs no `curl` or `sh`.
- `tumult-hold`, a native tool: `hold` waits a number of seconds (at most 3600) as a step of its own, and stops at once when the run is stopped.
- `tumult tools allow-host <host>` writes an `http_hosts` entry to the tool policy, with the same lock, owner and mode rules as `allow-step`.
- `tumult discover --plugin <name>` and the MCP fault catalog list the arguments that a native function declares.
- The manifest of a script plugin declares the arguments of each action and probe: a name, a type (text, whole number, number, true or false, duration, one of a list, or a file in the folder for files), and an optional pattern, range, default and required flag. Tumult refuses an argument a function does not declare, or a value its declaration does not take, before the run and again at the step. `tumult discover`, the catalog of MCP and of the API, and authoring list the declared arguments with their kind.
- The manifest declares the programs each function starts. A step finds only those programs, each resolved once from a fixed system path, and the run is refused before its first step when one is missing, with its name.
- `tumult-ssh` has a new function, `run_tool`. It runs an action or a probe of a bundled script plugin on a remote host: the script and the files it loads go to `sh -s` there, each argument as a quoted assignment, and nothing is installed. The declarations of the function hold, a file argument is refused, and the host key is always checked. The tool policy needs no entry for the tool; a key file or another check than the known hosts needs an `allow_remote` entry for the host, which `tumult tools allow-step` can write.
- CI lints the bundled scripts (`scripts/check-plugin-scripts.py`): no `eval`, no `sh -c` or `bash -c` with a variable in its code, every `TUMULT_*` value in double quotes, no recursive remove, no package manager, no download that runs, and no split value without `set -f`. It also refuses a value or a command output as the program, a pipe into a shell or a login shell, loading a file a variable names, trap code with a variable, a variable in the program text of awk, sed, perl or python, the sed `e` command, a package manager or `rmdir -p` by path, a download that is saved and then started, an unquoted copy of a value, and a split where file patterns are on again.
- `tumult tools allow-load-folder <folder>` lists a folder of k6 scripts in the new `load_scripts` field of the tool policy.
- The process actions of `tumult-process` take `count`: how many processes a name or a pattern may signal, from 1 to 16 (default 1).
- `RunConfig` has no default: a caller gives the tool policy (`RunConfig::new`), or names the policy of no file (`RunConfig::without_policy_file`).
- `tumult-containers` has `start-container` and `container-state` (prints the state the runtime gives, such as running, paused or exited, or absent). `start-container`, `stop-container`, `unpause-container` and `kill-container` take `if_not`: `ok` makes "already in that state" a success, `ok-or-absent` makes a missing container one too. `unpause-container` also takes `not-paused` (any state but paused passes) and `kill-container` takes `not-running` (any state but running passes).
- `tumult-db-postgres` has `ready` (the meaning of pg_isready), `server-version`, `query-scalar` (named read-only questions: `select-one`, `connection-count`, `in-recovery`, `row-count` of a named table, no free SQL) and `restart-if-down` (restarts the container of a server that does not answer `SELECT 1`). `kill-connections` takes `only_idle`, and `all: true` with `only_idle: true` ends the idle connections of every database. `row-count` refuses a table of the system catalog. The new functions and `kill-connections` check their host, user and port themselves, and can run inside a container with `container_id`; `stop-primary`, `start-primary` and `restart-if-down` act on the container `container_id` names.
- `tumult-db-redis` has `set-key`, `get-key`, `key-exists` and `delete-key` (the key starts with `tumult:`), `flush-db` (needs `confirm: true` and a test database, 1 or more; never database 0), and `dbsize`. Each of these new functions can run inside a container with `container_id`.
- `tumult-kafka` has `topic-exists`, `wait-topic` (its deadline is wall-clock time), `broker-count` and `create-topic` (the name starts with `tumult` and a `.`, `_` or `-`). Each can run inside the broker container.
- `tumult-network` has `host-lookup`, the first address of a name as the system resolver gives it. `ping-latency` takes `wait_s`, how long to wait for each answer. `tumult-stress` has `spawn-latency`, the time in milliseconds to start `sh -c true` (Linux only). `tumult-timewarp` has `token-result`, the line `token-ttl` wrote in the folder of the run.
- `tumult-hold` has `noop`: it gives back a fixed text of 1 to 200 characters and starts nothing. A placeholder step needs no `echo`.
- `tumult-agentic` is a native plugin, as `tumult agentic` runs it but with no program and no journal file: `smoke` runs the malformed-output smoke and takes no argument; `trajectory` runs the bundled trajectory pack its `pack` names. `tumult new` and the MCP scaffold write it as a native step.
- A target list for services. A manifest argument says that it names a target and of which kind: `host`, `host_port`, `address`, `address_list`, `container`, `namespace` or `url`. On the daemon and the MCP server, each such argument, its default included, must match a `targets` entry of the operator's tool policy (a host or an address with an optional port, a range of /8 or longer, /32 for IPv6, an exact container name or a `prefix*`, or `namespace:<name>`), judged on the filled value before the run and again at the step. A function that connects from inside the named container says `reached_from: container`; then the container is judged, and the argument still needs a plain form and no link-local or metadata address. A host that takes its port in another argument says so with `port_of`, and is judged at that port: an entry with a port holds that port only, one without holds every port. An entry of this machine (`localhost`, a loopback or unspecified address) names one port. In a `host_port` an IPv6 address is in brackets with a port, and a port is 1 to 65535 with no sign or leading zero. An optional target with no default says what a step without it reaches (`absent: all` or `absent: nothing`). The host patterns of the manifests take no number in another form. A script gets each host in the plain form the judge read. `tumult tools allow-target <target>` writes an entry. A metadata address is refused on the CLI and on a service unless an entry names it exactly, and a range never holds a loopback, link-local, metadata or unspecified address; `allow-target` warns of a range that holds only those. A bad entry is refused with its own line. A host must be in a plain form: an IPv4 address of four decimal numbers, an IPv6 address, or a name with a letter in its last label; any other form is refused before a program runs. Tumult does not resolve names: on the CLI a name that resolves to a metadata address is not caught. On a service the address rules hold for every target, and the list holds for each target but an argument used inside a listed container: the Kafka functions reach `kafka_bootstrap` and the Pumba ping reaches `ping_host` from the container. The URL of an `oha` load goes through the same rules as an HTTP step; on a service its host must be in `http_hosts`. The `listen`, `upstream` and `host` arguments of `tumult-net` are targets, judged against `targets`.
- On a service, a step of `tumult-kubernetes` names its namespace, which must be listed as `namespace:<name>`; a call with no namespace is refused. The step reaches the cluster of the service.
- On a service, a step of `tumult-cloud` runs only when the `cloud` list of the policy names its function as `<provider>/<function>`; a function that destroys needs a `!` at the end, and a function that starts a stored template names the one it may start, such as `aws/fis_start_experiment:<template id>`. `tumult tools allow-cloud` writes an entry.
- On a service, the inner function of `tumult-ssh` `run_tool` is judged like a script step: types, bounds and targets.
- A Kubernetes network policy names no namespace of its own, or the one of its step; it is refused before the run otherwise.
- The parameters of every template have a kind with bounds, such as a whole number from 1 to 64 or a duration with the bounds of its template (`ssh-stress`: 1 s to 1 h in `s`, `m` or `h`; `net-latency` `delay_ms`: 1 to 60000); `tumult new --from` refuses a value outside it before the fill.
- On a service, a `noop` whose text takes a secret or a configuration value of type env is refused before the run.
- `tumult-ssh` reads a port, `connect_timeout_s` and `command_timeout_s` from a var as their digits, with the same bounds.
- A draft of `tumult recommend` fits each argument its declaration refuses at the draft name: a key under `tumult:`, a topic that starts with `tumult-`, the least number, the first choice, or a switch left off.
- Tests: every template, written with `tumult new --from`, passes `tumult validate` and a dry run, and no process step of a template puts a value into the line of a shell: a value reaches `sh` only as an argument after the line. The `ssh-stress` command still holds `${cpus}` and `${duration}`, bounded by their kinds (a whole number; a duration of digits and a unit).
- `tumult-http` `sample`: sends 2 to 20 requests one after another, 50 to 1000 ms apart, and gives the count, how many got the expected status, and the min, p50, p95 and max time. It follows the host rules of `check`. It is not a load tool.
- `tumult-db-postgres` `drop-database`: drops one named database on purpose. It needs `confirm: true` and refuses `postgres`, `template0` and `template1`.
- A bundled plugin `tumult-rehearsal` rehearses a fault on files and a stand-in worker, only in the folder of the run: write, copy, move, remove and corrupt a file, fill a disk, make batch files, start, freeze, kill and stop its own worker, keep a CPU busy, and read each back.
- `tumult-rehearsal` `write-markers` writes markers (the time in ms) to a store and each one to a ledger, and `markers-lost` gives the seconds of confirmed markers the store no longer has. An `rpo` objective reads it as `probe.<name>.lost_s`.

- `tumult tools allow-function <plugin/function>` lets a run on a daemon or MCP server start one bundled function that its manifest marks. `tumult tools check-host <host:port>` says whether the tool policy lists a host, and changes nothing.
- A lab lesson check of a body value can name a `missing` value: the fact reads as that value when the object it is in is there without it, such as `"missing": 0` for a count.
- One run of `tumult-rehearsal` holds at most 32 areas, 4 running workers, 1024 MiB of files and 1000 files and folders, counted at any depth. Each step that adds a byte, a file or a folder checks the bounds and writes under one lock of the run. A step that would pass a bound is refused, and the message names the bound.
- A native plugin can mark a function as one a service starts only under an operator's entry, as a script manifest can. `tumult tools allow-function` takes a marked native function too.
- On a service the judge meets the `service_functions` entry of a marked function before any other list, so a caller without it never learns whether a target is listed. The form checks of the step itself come first: a placeholder, an argument the function does not declare, or a value out of its form. The MCP fault catalog names the exact form of that entry.
- `tumult tools allow-function <plugin/function> --for <value>` writes the wider forms of an entry: `--for <database>` for `drop-database` and `restore`, and `--for every-address` for a function that a step may give no target.

### Changed (demo)

- The Krönika demo experiments rehearse their faults with `tumult-rehearsal` and run no process step. A probe whose text changed keeps its question.
- The process kill example kills the stand-in worker of the run, so it no longer ends other processes of the user and is no longer host-changing.
- The phase 4 proof reads the rollback from the journal, and the placeholder steps of the demo and the proofs ask `tumult-hold` `noop` for their text.
- The DR runs of the docs pictures keep their store with `tumult-rehearsal` in the folder of each run, and no longer need a lab folder. Their probe of the store prints `present`.
- The phase 3 forecast proof starts its own daemon with a policy file of its own work folder that allows exactly its probe and its fault, as no tool of Tumult answers with the slow tail the forecast reads.
- `tumult recommend` suggests experiments for the registered definitions in the lake, with no model. Each suggestion names the target, the fault, the arguments with where each value came from, the rules that fired with their inputs, what it would prove (the hypothesis and the probe), a blast radius that says how the fault ends, the environment and tier with their source, and a draft. The text output adds a "Suggested experiments" section.
- It shows the 10 most urgent suggestions. Ask for 1 to 50 with `--limit`, or with `limit` on the MCP tool. The JSON output gains `candidates`, `candidates_total` and `not_offered`: the faults met before the limit filled, at most 50, each with its reason. With no suggestion and no limit asked, the JSON output is as it was.
- Five rules say why a fault is worth a run: `finding-without-retest`, `slo-without-experiment`, `dependency-without-fallback`, `never-tested` and `tested-long-ago` (30 days older than the newest run in the lake; no rule reads a clock). The same lake and plugins give the same suggestions, byte for byte.
- A plugin manifest says which kinds of target each function fits, with `fits`: `postgres`, `mysql`, `redis`, `kafka-broker`, `k8s-workload`, `http-service`, `container` or `host`. Every bundled function fits a kind or has a kept reason never to be offered. The rehearsal plugin, the `sample` probe of tumult-http and `drop-database` are never offered: a rehearsal acts in the folder of the run, and a dropped database is a drill a person plans.
- A suggestion is safe to run as written. A fault is offered only when a target argument aims it at the node, and when it ends by itself, also when its step is killed, or the draft holds a rollback that puts the target back. A Pumba fault stays in place when its step is killed, so it is never offered. Nor is a container stop or restart: it may finish after its step was killed, and the undo can not tell. A node whose recorded host is the machine that runs Tumult gets no fault. A fault that acts on the machine that runs Tumult, that changes a target for good, or that needs a person to decide, such as stopping a primary, is never offered. The probe aims at what the fault aims at.
- A draft passes `tumult validate`, the argument checks before a run and the tool policy of the CLI with no policy file. It sets only declared arguments and holds no `process` step and no secret. The suggestion says which operator entry each of its steps needs on a service.
- Text read from the lake is data: where Tumult reads a name or a run title, it removes escape sequences, every hidden character and the line and paragraph separators, and cuts it to 128 characters. Runs are still grouped by their stored title. A draft never carries a name that needed this. The agent prompt puts suggestions in a block marked as data, each value a quoted string.
- Suggestions read every registered definition. Over MCP, `tumult_recommend` needs the operator role, and an operator sees the suggestions for every environment.
- An experiment can set `rollbacks_only_after_method: true`: when the steady state fails before the method, no rollback runs. `tumult run` and the daemon honour it, also for a stop after the run ended and for a run found after a crash: the daemon writes `method_started` to the audit of the run before its first method step. The dry runs show it. Every draft sets it, so a draft never starts or unpauses a target that was already down. The default is unchanged.
- The rollback of a built experiment of `tumult-network` `partition-host`, `tumult-kafka` `partition-broker` and `tumult-db-postgres` `stop-primary` is their undo function.
- Docs: "How Tumult suggests an experiment", with the fit table and how each fault ends, which a test keeps the same as the manifests.
- `tumult tools check-host` takes `--policy <file>` and `--seat cli|service`, so an operator can check the file of a daemon with the rules of a service. It takes the file as a run does, and with `--seat service` it reads the system file, never the file in the home.
- Docs: [Upgrade from 3.1.1 to 3.1.2](docs/security/upgrade-to-3-1-2.md): one row for each change an operator must act on, with who it touches and what to do.
- `tumult tools allow-plugin` warns, by name, about each function of a plugin that declares no program, and about each `TUMULT_` argument its script reads that the manifest does not declare. A manifest of 3.1.1 declares neither: the upgrade page shows what to add, before and after.
- `kill-connections` and `connection-count` of `tumult-db-mysql` take `container_id` and `runtime`, and run the `mysql` client inside that container. `kill-connections` takes `only_idle`. `connection-count` now shows the message of `mysql` when the query fails.
- `tumult-net` has the probe `answers`: whether a port answers a greeting in time, such as `redis-ping`. A paused container keeps its port open and answers nothing, which `reachable` does not see. A step picks a greeting by name and never gives the bytes.
- `check` and `send` of `tumult-http` take `pad_path`: up to 60000 digits at the end of the path, to ask with a far too long URL.
- Tokens for MCP. Each user makes their own `kro_` token with `"kind": "mcp"`; an admin may make one for any user. It expires in 30 days by default, and at most 90 days ahead. A name has 1 to 128 characters with no control or format character, and a user holds at most 20 live tokens for MCP (the 21st gets 409). At most 10 tokens for MCP are made for one user in a minute; the next gets 429 with `Retry-After`. `GET /api/tokens/mine` lists your own tokens, and `POST /api/tokens/{id}/revoke` ends one of your own tokens for MCP; any other id gets the 404 of an unknown one. It names its user to the MCP server and opens no other route of the API than `GET /api/mcp/principal` and `POST /api/runs`. A token for the API does not open MCP. Lake schema v35 adds the column `tokens.kind`; stored tokens stay tokens for the API.
- The MCP server over HTTP, with `TUMULT_DAEMON_URL`, asks the daemon who each token names. The call has the role and the environments of that user. A missing token gets 401 with a plain challenge; an unknown, expired, revoked or wrong kind of token gets the same 401 with `error="invalid_token"`.
- One table gives each MCP tool and each resource request its least role, and whether it reaches every environment. A user with environments is refused what reaches every environment, as the API refuses its global routes. A tool or request with no row is refused. The SDK answers `ping`, `initialize` and the notifications itself, with no data of the workspace; `resources/templates/list` has the rule of the resources.
- An audit line `mcp.tool.audit` for each tool call and resource request: the user, the kind of caller, the client name as stated, the tool, a digest of the arguments, the outcome and the time. A request the gate refuses writes `mcp.http.refused`, at most once a second; `mcp.http.daemon_unreachable` and `mcp.http.host_refused` too.
- The daemon side of runs through an agent: a token for MCP may start a run with `POST /api/runs`, within the role and environments of its user. That user is the requester and can not approve it. The run keeps the event `through_agent` with the client name marked `(as stated)`, in the same transaction as the run, and the daemon logs `api.run.through_agent`. The client name keeps no parenthesis. Runs of `tumult_run_experiment` move through the daemon in the next part of this release.
- Limits of the MCP server over HTTP, with three promises: callers without a good token can not hold back a caller who is already in, from however many addresses; one account that misbehaves, with any number of tokens and connections, can not hold back other accounts; several accounts acting together can slow the server, and an admin disables them, with every call in the audit trail under its user. Each user has their own rate and at most 8 calls open at once (`TUMULT_MCP_CALLS_AT_ONCE`); one more waits up to 2 seconds, then gets 429. A call counts until its tool ends, also when the caller has gone, so one user can not fill the 10 calls the server runs at once for all users. A setting of `0`, or of 10 or more, lets one user fill them. Every request with a token for MCP asks the daemon; no answer is kept. The server remembers, by hash and in memory, the tokens the daemon accepted in the last 10 minutes with the user each named (4096 in all, 20 per user), and a token that named no one for 30 seconds. A known token takes the limits of its user before the question, so a request over them asks nothing, and the questions of one user hold at most a quarter of the pool of `TUMULT_MCP_LOOKUPS_AT_ONCE` (default 32). Any other token has the limits of its peer address (an IPv6 address by its /64): `TUMULT_MCP_LOOKUPS_PER_SOURCE` (default 2) open, and after `TUMULT_MCP_BAD_TOKENS_PER_SOURCE` (default 20, `0` turns it off) tokens that name no one in 30 seconds, 429 with `Retry-After` and no question; such tokens hold at most half of the pool. A question waits up to 2 seconds for a place in the pool, then gets 503; the bound of an address gives 429. Behind a reverse proxy every caller has the address of the proxy: a new caller's first request can get 429 while someone sends bad tokens through the same proxy, and for up to 30 seconds after. Set a rate limit and a bound on connections per client in the proxy; the server sets no bound on open connections.
- `make mcp-token` gives your own AI agent a token for tumult-mcp of the demo stack, as the user `demo-agent`, an operator, for 30 days. It prints the settings of an MCP client.
- An approval binds the tools of the plan too: the digest of the files of each script plugin, of the binary of the daemon for a native plugin, of every file in the admin folder of a k6 script, of the program of a `process` step and the files its arguments name, and of the lists `step_path`, `step_env` and `images` of the tool policy. The request of a run lists them in `tools`. The daemon reads the plan and the tools again when a person approves the run or uses break-glass, and when the run starts. When one changed, no step starts, the approval reads `voided`, and the run waits for a new approval. See [What an approval binds](docs/architecture/runs-and-approvals.md#what-an-approval-binds).
- A release says what its reader saw: `POST /api/runs/{id}/approve` and `POST /api/runs/{id}/break-glass` take the `pin` and the `binding` of the request. Without them, or with those of an old page, the answer is a 409 with the values of now. Krönika sends what its page showed, lists the tools with their digests, and says when the request changed and what changed.
- When a file that a `process` argument names changed, the 409 names the step and the argument. Break-glass starts such a run with the file as it is then, and the audit trail gets `files_bound_again`. See [A file that keeps changing](docs/architecture/runs-and-approvals.md#a-file-that-keeps-changing).
- The New run page of Krönika says in plain words what refuses a plan and what to do.
- Four run events, `request_changed`, `approval_voided`, `rollback_tools_changed` and `files_bound_again`, on the audit trail and for webhooks.
- `POST /api/runs/dry-run` answers whether the daemon would run the plan (`allowed`), its `tier`, `needs_approval`, `approver_role`, its `tools` when no rule refuses or holds it, and each refusal with its `rule`, its `reason` and what it `stops`. It starts nothing, and writes one line to the log of the daemon, `api.run.dry_run`.
- `tumult validate` warns when a program that a step or the load needs is not on this machine.
- `GET /api/runs/{id}` names who asked for the run (`requested_by`), who approved it (`approved_by`) and the admin who broke the glass (`break_glass_by`). The journal has the same names in an optional block, `people`, and the lake keeps them in `experiments`.
- Docs: [What a browser is told](docs/security/what-a-browser-is-told.md): the headers the daemon sends with each page and report, why, and what to change in a proxy to frame Krönika on purpose.
- MCP: five tools that answer from the facts Tumult holds. `tumult_risks` gives the ranked risks, as `GET /api/risks`. `tumult_due` gives the DR tests, SLO tests and evidence that are late. `tumult_run_findings` says what a run found and what it cost each SLO, or lists the latest runs. `tumult_compare_runs` gives each value that changed between two runs. `tumult_evidence` gives the runs behind a DORA article, a SHA-256 of what the lake holds of each, and what is missing. None of them starts, changes or approves anything.
- MCP: with `TUMULT_DAEMON_URL` the facts come from the daemon, asked with the token of the caller, so a user with environments sees only those. Without it they come from the local lake through the same handlers, with the same answer. The server never sends its own token for a caller.
- MCP: resources with a stable address for the fault catalog, the tool policy, the DR tests that are due, the GameDay board and scoreboard, a risk, a run and a Star Map node.
- MCP: six prompts: `what-next`, `design-experiment`, `analyse-run`, `plan-dr-test`, `plan-gameday` and `draft-evidence`. The text is fixed and has a version. Each says that a model can not run or approve.
- An answer with facts is at most 32 kB of text and says in `cut` what was left out. `empty` says of each empty list whether there is none or it is not known. `tumult_evidence` says in `judged` whether the article was judged, does not apply, or was not judged, with the reason. An answer that had facts always keeps some: when the lists are down to one row, long texts and names are cut and end with `[cut]`. The links have 8 kB of it. Text from journals and telemetry loses every character that a reader cannot see, is cut at 1,000 characters, and is marked as data from outside.
- One call that reads facts takes at most 30 seconds. These calls have 10 places of their own, at most 4 for one user, so a slow daemon holds up no run and no other tool.
- `GET /api/experiments` takes `env`: the newest runs of one environment.

### Changed

- The generator reads the newest version of a definition in each environment it was registered for. A candidate and a draft hold nothing of an environment the caller does not see. A user with environments gets no reason from the declared topology either: it names no environment, and the Star Map hides it from them. A name that holds `${` gets no draft.
- Plan a GameDay in Krönika starts with the experiments its link names, and shares its default day with `tumult_draft_text`.
- A run of the daemon or of MCP reads a variable or a secret file of its host only when the tool policy of the operator lists it: each variable by its exact name under `env_names`, each folder of secret files under `secret_sources`. Without a list it reads none. A secret file must be a regular file in that folder, owned by root or the user of the service, that no other user may write, of at most 64 KiB. Such a value may fill only the value of a step argument or of a step env entry. Validate, dry run, launch, schedules, game days, recovery and the MCP tools refuse a run that needs more before it starts, and the refusal names the command to run. After the upgrade, list what your runs read: `tumult tools allow-env <NAME> --policy <file>` for each variable and `tumult tools allow-secret-folder <folder> --policy <file>` for each folder. The variables of the services of Tumult are never read. The CLI reads the environment of the user as before.
- Every program Tumult starts for a step, on the CLI too, starts with a small environment: a fixed `PATH` of the system folders, `HOME` and `TMPDIR` in a folder of its run, `LANG` and `LC_ALL` set to `C.UTF-8`, the settings of Tumult that the bundled plugins read (such as `TUMULT_PUMBA_IMAGE`, `TUMULT_K6_BINARY` and `TUMULT_OTEL_ENDPOINT`), and the values of the step. A step that needs another variable of the environment of Tumult, such as `DOCKER_HOST` for Pumba on a remote Docker daemon, gets it when the operator lists it: `tumult tools allow-step-env <NAME> --policy <file>`. A step that needs a program outside the system folders finds it when the operator lists its folders under `step_path` in the policy file. A step may not set `PATH`, a variable of the loader or of a shell (any `LD_` or `DYLD_` name, `BASH_ENV`, `ENV`, `IFS`, `PYTHONPATH`), a variable that changes how a shell, a runtime, a tool, the C library, TLS or a proxy behaves (such as `HOME`, `NODE_OPTIONS`, `KUBECONFIG`, `PGPASSFILE`, any `GIT_`, `SSH_`, `DOCKER_` or `SSL_CERT_` name, and the proxy variables), a `K6_` or `OTEL_` name, or a variable of a service of Tumult, in any case; the operator passes such a variable with `tumult tools allow-step-env`. On the daemon and MCP a step also may not set a setting of the operator, `TUMULT_RUN_DIR`, `TUMULT_FILES_DIR`, or a `TUMULT_CONFIG_*` or `TUMULT_SECRET_*` name, also under an `allow_steps` entry; `allow-step` says so when it writes one. A policy file whose `step_env` names one a step may never get is refused, with its line. A folder under `step_path` must be owned by root or the user of the service. k6 and oha start the same way, and the chaos proxy daemon of `tumult-net` gets only the variables of its log.
- On the daemon and MCP a step gets a value of the server only where its own argument or env value names it: the `TUMULT_CONFIG_*` and `TUMULT_SECRET_*` variables are given on the CLI only. A run never reads a `TUMULT_*`, `TUMULTD_*` or `KRONIKA_*` variable but `TUMULT_ENVIRONMENT`, nor a header or a client key of the OTLP export. After the upgrade, a step that read a file of the home folder of the service needs its variable under `step_env`; see [Variables and secrets](docs/guides/variables-and-secrets.md#after-the-upgrade).
- The name of a configuration value, of a secret group and of a secret is plain: a letter or `_`, then letters, digits, `_` and `-`. A file with another name is refused with its line, and a `--var` name is plain names joined by dots. The check of where a value of the server may go fills the experiment as the run does.
- A secret folder may not be `/` or a file system of the kernel, `/etc`, `/home`, `/root`, `/var`, `/run` or the temp folder as a whole, a home folder, or a folder that holds, lies above or lies in a file or folder of Tumult: the policy file, the folder `.tumult` of the home (also with `HOME` unset), the lake, each path a `TUMULT_` or `KRONIKA_` setting names (a relative one from the working folder), the key and certificate files of the OTLP exporter, and the workspace of the MCP server. A path that is not there yet is judged by its nearest folder that is. Root or the user of the service owns it and each folder on the way to it, with no other user who may write them; the listed folder may be a sticky one, as the mount folder of a Kubernetes secret volume is. The same rule holds when an admin lists it, when a policy file is taken and at each read. A secret file with more than one name is not read. See the table of layouts in [Variables and secrets](docs/guides/variables-and-secrets.md#on-the-daemon-and-mcp).
- A value of the server fills only the value of an argument or of an env entry of a step's own provider; a tolerance, a label selector and the key of an argument take none.
- k6 gets only the host and the port of the OTLP endpoint of the process, and sends with no TLS when the endpoint is `http`. Its output `opentelemetry` needs k6 1.4.0 or newer.
- A stored rollback that can not be filled again (the tool policy no longer lets it run, a listed variable is unset, the stored plan can not be read) leaves its run in `rollback_pending`, with an error that starts "a fault may still be active", a `rollback_failed` audit line, and the command of the admin in the log of the service. Once the cause is fixed, an admin runs it with `tumult rollback retry <run-id>` (`POST /api/runs/{id}/retry-rollback`, admin only), or restarts the daemon. The answer is in fixed words, and the audit trail of the run names who asked.
- A run never reads a header, a key or a certificate file of the OTLP export, for any signal.
- A daemon or MCP server writes a file for a caller only outside the folders the tool policy lists (`load_scripts`, `secret_sources`, `allow_plugins`, `step_path`), the folder of the policy file, the folders of a run and the files and folders of Tumult, also through a link and also over a file that is there. This holds for every path argument of every MCP tool, each `store_path` with its `.wal` file and `.tmp` folder, the journal of a GameDay and the journals of the autopilot; a path with a `..` is refused, a part of a path that is not there yet meets a listed folder in any case, and a refusal names the path as the call wrote it. See [File arguments](docs/guides/mcp-guide.md#file-arguments).
- On a service a k6 script runs only while it and each folder up to its listed folder are read-only to the user of the service: no write bit for the owner, another owner than that user, or a read-only mount. A service that runs as root needs a read-only mount. `scripts/gameday-demo.sh` keeps `examples/k6` read-only while its server runs, and first refuses to start when the folder holds a file git does not track or that differs from the index. `tumult tools allow-load-folder` shows what the folder holds and asks you to check it. A refusal of a load script to a caller names the script as written and no folder of the host.
- A retry of a pending rollback and the reconcile at a start of the daemon take one lock.
- The refusal of a number, a duration or a size out of its range names the bound, not the value.

- The docs have a new series, [From SLI to DORA](docs/sli-to-dora/index.md): six short how-to pages, from the number your users feel to the files for DORA. A new page, [What the labs bring](docs/get-started/learn-labs.md), says what each lab teaches and gives you, and each chaos lesson has a page of its own. The sidebar puts the labs, the series and a Security section first.
- The release workflow publishes the images and the GitHub release when the three Linux builds pass, even if GitHub gives the macOS builds no runner, once the repository variable `RELEASE_LINUX_ONLY` names the tag. The rule is three failed macOS attempts in a release first. The release notes then say that the macOS binaries come with the next release, and the CHANGELOG section of that release says that it has none because GitHub had no macOS runner.
- The standalone chaos lab runs Tumult 3.1.1.
- A file that an argument of `tumult-db-postgres`, `tumult-loadtest` or `tumult-timewarp` names stays in the folder for files: `TUMULT_FILES_DIR`, by default `~/.tumult/files`. A relative name starts there, and no longer in the folder of the run. Use a plain name, or set `TUMULT_FILES_DIR` to the folder you used before. A step that names no file does not change.
- k6 no longer fetches another k6 binary for a script that imports an extension. `examples/k6/build-k6.sh` builds the k6 that `examples/k6/pg-load.js` needs. `TUMULT_K6_BINARY` names it for a `load:` block; `k6-start` runs the `k6` of the system path.
- One person approves a run, whatever its tier. Tier T3 asked for two approvers; it now needs one admin who did not ask for the run. The approval of a run without an execution binding binds that exact plan to the environment and the target of the request, for that one run, so no bindings file is edited. When the plan changes after the request, the run ends `failed` and no step starts. A run that waits from an earlier version is released by one approval, also when it already has one of two.
- One person approves a manual record of every exercise type, DR failovers included. The house parameter `manual_required_signoffs` has no effect. An org file that sets it is still read, `tumult org check` warns of it, and the daemon logs it.
- A daemon without an autopilot policy runs a tier T3 run that a person asked for and an admin approved. Where `KRONIKA_AUTOPILOT_POLICY` names a policy, its limits still hold the approval: the policy is off, the target is not enrolled, another run is active, the daily limit, or the business hours. An SLO in freeze holds the approval with and without a policy. A policy file that does not load refuses every T3 approval. **Approve** answers 422 with the `rule` and a `reason`.
- The approval request of `GET /api/runs/{id}` and `GET /api/approvals` has `approver_role`, the role that approves it. The Approvals page shows it, and offers **Approve** for a T3 run only to an admin. An approver can still reject it.
- The evidence pack says that one person approves a change, and shows an older request for two approvers as it was asked and approved.
- Each deployment gives `tumult-mcp` a workspace apart from the lake: `/workspace` in the image, in `docker-compose.tumult.yml` and on Kubernetes (a new claim, `tumult-workspace`), `/var/lib/tumult-workspace` with systemd, and `/demo` in the demo stack. Copy your experiments and journals there when you upgrade: see [the MCP server in production](docs/guides/production-deployment.md#mcp-server).
- `tumult_topology_import` needs the role `admin`, as `POST /api/topology` does, and has the destructive hint. `TUMULT_MCP_TOKEN` is an operator: name an admin in an auth file.
- `tumult_report` writes a new file only. `force` of `tumult_run_experiment` and `tumult_gameday_run` replaces a journal and no other file.
- `agent_timeout_secs` of `tumult_recommend` is 600 at most.
- The SSH library `russh` is at 0.66. Keys with a passphrase, ECDSA keys and servers that take only AES or a classic key exchange work as before.
- The images of the labs run Python 3.13, and the SSH test server of the demo runs Alpine 3.25.
- The packages of the web UI, the labs, the demo app, the diagrams and the checks are at their current versions. Rust stays at 1.92 and Node at 22, in the images as in CI.
- The second round of package updates is in: `jsonschema`, `clap`, `hyper-util`, `tonic-prost-build`, Playwright, the test tools, the Node types and two CI actions. TypeScript stays at 6: version 7 is a new compiler that the lint tools do not take yet.
- The MCP server runs on `rmcp`, the official Rust SDK, in place of `rust-mcp-sdk`. The 44 tools, their arguments, their answers and their roles stay as they were. The list of tools now also describes the items of the lists `tumult_manual_create_draft` takes.
- What an MCP client sees differently after the move:
  - A request before `initialize` gets an answer: an error that says which fields it lacks, or the result when it is a full request of 2026-07-28. Before, `tools/list` was answered and `server/discover` got no answer.
  - `initialize` for a revision the server does not know is answered with 2025-11-25. Before, it got no answer or the same revision back.
  - A method the server does not have gets -32601 (before -32603), and a tool call with broken params gets -32602 (before -32601). `resources/templates/list` gives an empty list.
  - A batch, more than one message in one request, is refused.
  - Over HTTP a refused request has a plain text body where the SDK refuses it (400, 404, 406, 413, 415). The 401 and 403 of Tumult stay as they were. The end of a session gets 202 with no body, and only the answer to `initialize` has the session id header.
  - A session over HTTP ends after 24 hours without a request.
  - A client without a session has the rate limit of its token.
- docs: Star Map data, ChaosGraph, entity events, disaster recovery, the experiment format, the lake and SQL guide, telemetry and the HTTP API each open with a data model diagram, with field tables and worked examples. Star Map data and disaster recovery are split by task; old links keep working. A new page, What the lake holds, maps every lake table.
- docs: the DORA score page is split by task into eight short pages, each with a data model diagram, field tables and a score worked out step by step. Old links keep working.
- docs: the SLIs and SLOs guide is split by task into six pages, with a data model of the SLO tables and the demo SLOs counted step by step.
- docs: objectives, DORA exports, data portability, regulations, the regulatory mapping and the resilience metadata standard each open with a data model diagram, with tables and worked examples from the demo and the shipped examples.
- scripts: `check-doc-density.py` reports a docs page with no diagram, no table, or more than 300 words of prose with no picture, table or code.
- Docs: the SQL analytics guide is rebuilt around worked queries, each with the rows it returns on a lake of seven small runs.
- The kept catalog of a fresh lake (`tumult-lake/tests/golden/catalog.txt`) lists the columns of each view.
- Docs: the Krönika pages reference is split into one page for each area of the app: shared parts, evidence, recovery, runs, manual records, telemetry, reports and admin. The old address keeps an index with a table of every page of the app (route, what it answers, who may open it) and the old anchors. Each page has a data model and a parts table that names the endpoint and the lake table of each part.
- CI: `scripts/check-kronika-pages.py` reads the split pages. It also fails when a route of the app is missing from the index table, when an indexed route has no section, when the role in the index differs from the route table of the daemon, and when a parts table names an endpoint that the page does not call.
- Docs: the incident file, read the evidence, Star Map, how a run works and logging pages open with a data model, put their main things in tables, and work through real examples.
- The web UI and the pages of the labs are checked with ESLint 10.17, and the web UI with svelte-check 4.8.
- The agent of the chaos lab uses the certificate bundle of certifi 2026.11.20.
- The `uuid` library is at 1.29.3.
- The release workflow builds and signs in to the registry with docker/setup-buildx-action 4.4.1 and docker/login-action 4.8.0.
- An experiment runs only the tools Tumult provides: its native actions and its bundled script plugins. A `process` step runs only under an exact `allow_steps` entry of the tool policy. An SSH command runs only under an exact `allow_remote` entry. An image that is not a default of Tumult runs only when the policy lists it. This holds for `tumult run`, `tumult gameday run`, the daemon, the worker that starts a stored run, and the run, game day and autopilot tools of the MCP server.
- The tool policy is a TOON file that the admin owns. The CLI reads `/etc/tumult/tools.toon`, else `~/.tumult/tools.toon`. It is never read from the working folder, an experiment, a workspace or a call. A file that can not be read, that others may write, or that holds a field it does not know refuses the run.
- The run judges the whole plan before its first step, with its values filled in: the method, the rollbacks, the steady state, the guards, the controls and the load. It names every refused step at once, with the rule, and never a value. A run whose rollback is refused does not start. Each step is judged again when it starts.
- `tumult validate` and `tumult run --dry-run` say the verdict of the tool policy, and how an admin allows a step.
- A run that uses an entry of the admin warns in its log, and the journal records the digest of the policy file and the steps that used an entry.
- A script plugin runs only from the folders `TUMULT_PLUGIN_PATH` names, or an `allow_plugins` folder of the policy. A run no longer takes a plugin from `./plugins` or `~/.tumult/plugins`: set `TUMULT_PLUGIN_PATH` to that folder.
- Shipped experiments, examples, lab lessons and templates that use a `process` step are refused until an admin allows each step. A later release moves them to native actions.
- `tumult autopilot` reads the tool policy of the CLI: `/etc/tumult/tools.toon`, else `~/.tumult/tools.toon`. It does not read `TUMULT_TOOL_POLICY`, which names the file of a service.
- An SSH command runs only under an `allow_remote` entry that names its user and its port, as well as its host, command and key file. Trust on first use needs its own flag in the entry, as accepting any host key does.
- A policy file is taken only when it is a regular file, root or the user that reads it owns it and each folder on the way to it, no one else may write them, and a link to it leads to such a file. What is at the path is judged before it is opened, and the file read must still be the file at the path. A sticky folder, such as the temp folder of the system, is no place for a policy file. A file that the operator names for the daemon or the MCP server must exist, or the service does not start.
- A caller of the daemon API or of an MCP tool learns only that the tool policy could not be taken; the log of the service says which file and why.
- A step may not set `TUMULT_CONTROL_EVENT` or `TUMULT_CONTROL_ACTIVITY`, nor pass the arguments `control_event` or `control_activity` to a script or native step: only Tumult sets them, for a control.
- `tumult tools allow-step` keeps no secret and no value from the environment or `--var` in any part of an entry (also the name of a variable) unless told, writes under a lock beside the file, writes through a link only when its user owns the link and the file, and makes a new file only in a folder of its user. It picks a step by its name as the run fills it in and checks that same step as written; a step whose name takes a value from outside the experiment is refused. It judges the place before it makes a folder, a lock or a temp file there. Each policy file has its own temp file, which is never followed and is removed when a write fails.
- What a remote caller reads before the first step of a run (the MCP run and game day tools, the error of a daemon run, the answers of the daemon API) is made only from fixed words, positions and the experiment as written. A refused step or SLO is named as the file writes it. A filled experiment that fails its checks gets a fixed answer there. The full text goes to the log of the service, and `tumult run` and `tumult gameday run` still show it to their user.
- An event of a service log that holds a filled value stays in that log: no binary sends it over OTLP, so it never reaches the lake whose logs a viewer reads.
- The second check of the tool policy, by the runner before its first step, is named the same way.
- The run queue of the daemon checks the written form of a definition before it fills in any value, as `tumult run` and the MCP run tool do. A placeholder that nothing fills is still named when the run gives its values.
- A control of any kind (process, script or native) gets its event from Tumult after its step is judged as written; a declared value gives way. A step that sets the event itself is refused, also as a rollback that runs alone.
- The bundled script plugins are in the binary: a run never reads them from disk. A folder `plugins` next to an experiment or in the working folder no longer replaces a bundled plugin, for `tumult run`, a game day, a run of the daemon and a run over MCP.
- A run copies each script plugin it uses to a private folder in the temp folder (mode 0700, no file of it may be written), checks the digest before the run and before each step, and removes the folder at the end of the run, also when the run fails or is refused. A script that climbs out of its folder with `..` stays in that private folder.
- A plugin of your own runs only from a folder that `allow_plugins` in the tool policy lists, with the digest it lists. A plugin whose files changed is refused with its name, both digests and the command that allows the new files. When it has the name of a bundled plugin, the bundled plugin runs and a warning says so; a changed copy of a bundled name does not stop the bundled plugin. When two allowed folders hold a plugin of one name, the first in the tool policy runs and a warning names the other. A relative folder in `allow_plugins` is refused with its line. Each run checks again who may change the folder.
- The Docker images, the labs image, the compose files and the runs of the DR and resilience labs no longer set `TUMULT_PLUGIN_PATH`. The images keep the `plugins` folder for the experiments, the clock-skew template and the DR lab restore that read a plugin script by its path.
- The shipped experiments, lab lessons, templates, proofs and docs run an HTTP check with `tumult-http`, not with `curl` in a shell. Before: `path: sh` with `"-c", "curl -sf -m 5 http://demo-app:8080/health"`. After: `type: native`, `plugin: tumult-http`, `function: check`, with `url`, `body_contains: ok` and `timeout_s: 5` as arguments. A check passes on a 2xx answer; `curl -f` also passed a 3xx one.
- A wait for an HTTP state is a `wait_until` of `tumult-http`. Before: a shell loop of `curl` and `sleep` until the status is 503. After: `function: wait_until` with `expect_status: 503`, `interval_s: 0.5` and `deadline_s: 30`.
- A hold is a step of `tumult-hold`. Before: `"-c", "sleep 6"`. After: `plugin: tumult-hold`, `function: hold`, `seconds: 6`. A sleep then a check is now a hold and a check.
- `tumult-hold` takes `seconds` as a text that holds a plain decimal number, such as `"30"`, with the same limits. A var fills a value as text, so `seconds: "${hold_s}"` works now.
- The check before a run (`tumult validate`, `tumult run`, the daemon and MCP) judges the arguments of a `tumult-http` or `tumult-hold` step with the code of the tool. An argument the function does not take, a missing required one, and a value of the wrong type or outside its limits are refused before the first step, with the step, the argument and the limit. A value that a var fills is judged after the fill.
- Pause, unpause and signal steps of a container are scripts of the bundled `tumult-containers` plugin, and the packet counters of the pumba example are a script of `tumult-pumba`.
- `tumult new`, the scaffold of the API and of MCP, and the web wizard write the steady-state probe as a `tumult-http` check. The default probe checks `http://<target>/health`. The scaffold refuses `probe_command` and names `probe_url`: MCP as invalid input, the API with a 400.
- The TOON example in the prompt of the agent uses `tumult-http` and a plugin script, and the prompt no longer offers process steps.
- The demo stack names its tool policy with `TUMULT_TOOL_POLICY`: `docker/policies/demo.toon` lists the hosts the `tumult-http` steps of the demo call. The labs image holds `docker/policies/labs.toon` as its system policy. So in the labs image the CLI does not read `~/.tumult/tools.toon`: an entry for the labs goes into the system file, by its admin.
- CI: `scripts/check-process-steps.py` counts the process steps of the shipped files per group and place, and fails when a count goes up or when an HTTP check, a wait, a hold, a container step or a bundled script by its path comes back.
- On the daemon and the MCP server, each SSH step needs an `allow_remote` entry that names its host, its user and its port, also a step that runs a bundled tool. An unlisted host is refused before Tumult connects, and the refusal names `tumult tools allow-step`. The CLI keeps its rules.
- The `script` of the load section and the `k6_script` of `k6-start` follow one rule. On the CLI the script is a file inside the working folder of the run or the folder for files. On the daemon and the MCP server it is a bundled script, or a file in a folder of `load_scripts`. The script is a regular file, with every link followed, and no `..` leads out of its folder. A k6 script in the workspace of the MCP server runs only when the operator lists its folder. `scripts/gameday-demo.sh` runs the PostgreSQL GameDay through the MCP server; its k6 load is refused until the operator lists `examples/k6`. A draft of `tumult recommend` gives an address argument `192.0.2.10`, an address kept for documentation.
- `tumult-process` never signals pid 0 or 1, Tumult, its parent or a process Tumult started. A `pattern` holds at least 6 characters and signals one process unless the step gives `count`. The docs say what is not stopped: a step can still stop any process of the user of Tumult by name.
- Each text argument of a bundled plugin that reaches a program has a type or a pattern. `otel_endpoint` is an http or https URL without a user or a password. The `container` of `tumult-pumba` is a container name, or a `re2:` pattern of plain signs.
- The JSON that the pumba, PostgreSQL and Redis scripts print holds each value as JSON text.
- Each entry of the private PATH of a step is a wrapper that starts the program by its real path, so a program runs from its own folder. A script always runs with that PATH.
- The catalog lists only the arguments a function declares, and marks a function that declares none as taking none.
- `skew-clock` and `clock-offset` of `tumult-timewarp` run the fixed command `date -u +%s`; no setting names another one. `TUMULT_FAKETIME_CMD` and `TUMULT_TARGET_CMD` are no longer read.
- The probes of `tumult-kafka` run `kafka-topics`, `kafka-consumer-groups` and `kafka-broker-api-versions`, or their `.sh` names, from the system path of Tumult. `TUMULT_KAFKA_DIR` is no longer read.
- `k6-start` of `tumult-loadtest` runs the `k6` of the system path, with extension downloads off. Its PID file and its default results file are in the folder of the run, and `k6-stop` of the same run reads that PID file and removes it only when `k6-start` wrote it. `k6_binary` and `k6_pidfile` are no longer arguments.
- The clock, token and worker actions of `tumult-timewarp` keep their files in the folder of the run. `tw_state_dir` is no longer an argument. Two shipped demo experiments run timewarp scripts by path through a `process` step, which gets no folder of the run: `demo/experiments/demo-timewarp-clock.toon` and `demo/experiments/demo-timewarp-entropy.toon`. Their timewarp steps now fail until they become script steps.
- The process plugin refuses a name or a pattern that starts with `-` or does not hold three letters or digits in a row, and passes it after `--`. The container, Kafka, network interface and database host, port and user arguments refuse a value that starts with `-`.
- A plugin of an admin folder whose manifest declares no arguments takes none, and its steps find no program but the shell builtins. Declare them in its manifest.
- An entry of the private PATH of a step stops a program that starts its own name again through PATH in the same process, with a message that names the program and its path. A program that starts its own name in a new process runs as usual.
- The `otel_endpoint` of `k6-start` follows the host rules of an HTTP step, before the run: on the daemon and the MCP server its host is in `http_hosts`, and on the CLI it is no metadata or link-local address.
- On a service, all runs share the folder for files for now.
- The k6 output `influxdb=<address>` follows the host rules of an HTTP step, before the run and at the step. Every other output that writes no file is its name alone.
- The daemon and the MCP game day judge a `load:` block with the tool policy of the run, and find the bundled k6 scripts on a service as on the CLI.
- `tumult tools allow-load-folder` refuses the root, a system folder, a folder of the kernel or of devices, and a folder that holds, lies above or lies in a file or folder of Tumult (the workspace of the MCP server stays open), and a run refuses a script in such a folder that a policy file lists. Like the other allow commands, it refuses to write a home policy file that a system policy hides.
- A script step finds the programs its plugin declares on the path of the steps of its run: the `step_path` of the tool policy, or else the fixed system path that process steps get. No step sets a `TUMULT_ENTRY_*` name.
- A process `name` of `tumult-process` is the whole name of a process, with each `.` a dot, and it signals at most `count` processes. A `pattern` holds at least 6 characters other than `.`.
- Every count, time, size and rate of a bundled plugin has a lowest and a highest value. A percentage runs from 0 to 100, and a time is at most the longest step. A `-` before a zero is below a bound of zero. `k6_duration` is a duration.
- A script step without `timeout_s` ends after 300 seconds, and a `timeout_s` above 3600 seconds is refused.
- The lint of the bundled scripts also refuses a value as the program of `env`, `timeout`, `nice`, `nohup`, `setsid`, `xargs` or `find -exec`, the same rules inside the fixed code of `sh -c`, awk that starts a command a variable names, a here-document with an expansion that a shell reads, and a program named by its full path.
- The PostgreSQL password file of a step is in the folder of its run.
- The fault catalog of MCP names the kind of each argument and `takes_no_arguments` in its description and output schema.
- `partition-broker` of `tumult-kafka` runs on the machine of the broker and fails when `broker_ip` is not one of its addresses (it reads them with `ip -o addr show`, now a declared program). Its `iptables` rules name `broker_ip` and drop the Kafka traffic both ways between it and each address of `cluster_ips`: connections a peer opens to the broker's `kafka_port`, connections the broker opens to a peer's `kafka_port`, and their answers; nothing else. Before, the rules named no broker address, dropped only connections the peers opened, and `broker_ip` only reached the messages. The rules are added as one set: when one can not be added, the others are removed and the step fails. The rollback removes each rule of the set, and each rule of an older `partition-broker`, only where it is there.
- The MCP fault catalog leaves out a function a service never runs, such as one on a Kubernetes node, and gives a function whose step runs on a service only under an entry of the tool policy the field `on_a_service`: `needs an operator entry:` and why, from the judge of a service.
- `kill-broker` of `tumult-kafka` no longer takes `broker_host`, which it never used: it acts on the machine the step runs on. An old experiment that gives `broker_host` is refused with `` invalid argument `broker_host`: tumult-kafka::kill-broker takes no such argument. It takes: signal ``; remove the argument from the step.
- The demo, the examples, the GameDays, the templates of `tumult new` and the examples of the docs run Tumult's own tools where the move is exact. One step per group, before and after:
  - Tumult's own command: `sh -c "tumult agentic trajectory --pack reflection-loop ..."` is now `tumult-agentic` `trajectory` with `pack: reflection-loop`, and `tumult agentic smoke` is now `smoke`, which takes no argument. The step keeps its report in the journal of the run; it writes no journal file and no `agentic_*` lake rows. Nothing in the demo or the docs reads them.
  - Remote shell: `ssh -i <key> -p 12222 ... 'echo alive'` is now `tumult-ssh` `execute` with the same host, user, port, key and command, taking any host key and keeping none; it waits 10 s to connect and 10 s for the command, where the old step had 10 s in all.
  - Load tool: `k6 run --vus 5 --duration 20s examples/k6/pg-load.js` is now `tumult-loadtest` `k6-start` with the same script, users and duration, and `k6-stop` in the rollbacks.
  - Pumba: `docker run ... pumba pause -d 3s docker-kafka-1` is now `tumult-pumba` `pause-container` with the same pinned image.
  - Database question: `docker exec docker-postgres-1 psql ... 'SELECT version()'` is now `tumult-db-postgres` `server-version` with `container_id`.
  - Database change: `psql ... pg_terminate_backend(...)` is now `tumult-db-postgres` `kill-connections` with `container_id`.
  - Redis: `docker exec docker-redis-1 redis-cli ping` is now `tumult-db-redis` `redis-ping` with `container_id`.
  - Kafka: `kafka-broker-api-versions.sh ... | head -1` is now `tumult-kafka` `broker-count`; the tolerance is a count of 1 or more.
  - Host network: `dig +short google.com | head -1` is now `tumult-network` `dns-resolve`.
  - Host stress: `stress-ng --cpu 0 --timeout 10s` is now `tumult-stress` `cpu-stress`.
  - Placeholder: `echo ready` is now `tumult-hold` `noop` with `text: ready`.
  - Container in any state: `docker unpause docker-redis-1 2>/dev/null || true` is now `unpause-container` with `if_not: not-paused`; another error of docker now fails the rollback.
  - Container start and stop: `docker stop my-dependency-container` is now `tumult-containers` `stop-container`.
  - Timewarp: `sh -c "/opt/tumult/plugins/tumult-timewarp/actions/restore-clock.sh"` is now `tumult-timewarp` `restore-clock`.
- The demo policy file lists the targets of the demo steps (`demo-app`, `demo-postgres`, `demo-postgres-standby`) and the folder of the k6 scripts of the examples as the demo stack mounts it. The labs file lists its two Postgres containers, passes the variables the lab helpers and `psql` read to a step, and puts the PostgreSQL client first on the path of a step.
- Templates: `cpu-stress` and `memory-stress` take `seconds` in place of `duration`; `clock-skew` takes no `plugins_dir`. `net-latency` takes `delay_ms` in place of `delay` and runs `tumult-network`, so start it with `sudo`; its pings wait 2 seconds. `ssh-stress` keeps `ssh_port` and `duration`, takes any host key and writes none, and waits 10 s for the connection and 10 s or 30 s for the command. `pg-kill-connections` ends the idle connections of every database, as before.
- CI: the process step ratchet holds eight more groups at zero. Each step this change keeps has a group that names why; the older groups keep their names.

### After the upgrade

For daemon and MCP operators. A step that names a host, a container, a Kubernetes namespace or a cloud function, and an `oha` load, is refused until the tool policy lists it:

- A host, an address, or a container: `tumult tools allow-target <name>`, such as `tumult tools allow-target demo-postgres`. `localhost` and `127.0.0.1` need their own entries with a port, also for a default, such as `tumult tools allow-target localhost:5432`. The same holds for `http_hosts`, and for the other names of this machine such as `host.docker.internal`.
- A namespace: `tumult tools allow-target namespace:<name>`.
- A cloud function: `tumult tools allow-cloud <provider>/<function>`, with `!` for `aws/ec2_terminate_instance`, and the template for `aws/fis_start_experiment:<template id>` and `azure/chaos_start:<subscription>/<resource group>/<experiment>`.
- The host of an `oha` URL: `tumult tools allow-host <host>:<port>`.

A file with `cloud: true`, a range shorter than /8 (/32 for IPv6), a host in a numeric form such as `0x7f.1`, `localhost` without a port in `targets`, or a template cloud function without its template is refused, with its line. A daemon or MCP server also refuses `localhost` without a port in `http_hosts`; the CLI takes that entry and needs none of the rest.
- The performance, resilience and DR labs run only the tools Tumult provides. Their control calls (a fault, a reset, a stop or pause of a server, the build of the shop) are `tumult-http` `send` steps. The control token comes from the environment of the run as `${secrets.lab.control_token}` and goes only in a header.
- The health reads and waits of the labs are `tumult-http` `check` and `wait_until` steps. A guard or probe that read a printed status now reads the line of `tumult-http`, such as `"status":200`.
- The chaos lab sends its fault and its reset with `tumult-http`, and measures with the new `tumult-http` `sample`: 8 requests 80 ms apart, with the p95 in the output. The lab reads the measures from the journal, so they show when the run ends.
- A lab lesson can check a value of the JSON body a `tumult-http` step got: `step.<name>.body.<key>`, with a `.<key>` for each object it is in. The resilience and DR lessons now check `step.how-the-shop-paid.body.payment.fallbacks` and `step.orders-app-writes-to-the-standby.body.server`.
- Outside the labs image, a lab lets its run send the control token to its own targets only: it adds each target to the tool policy of the run's home with `tumult tools allow-host`. In the labs image the system policy lists them.
- The labs policy lists the hosts the lab steps call, the database servers they reach, `PGPASSWORD` for the steps, and the path of the PostgreSQL 16 client. It passes no other variable to a step and allows no process step.
- The DR lab no longer restores a lost database in a rollback step. The lab restores it after every run that did not complete, now also when putting the pair back failed.
- The DR lessons and the example `postgres-restore-rpo` lose the database with the new `tumult-db-postgres` `drop-database` action.
- The step program of the resilience lab is gone, and the chaos helper only measures.
- `entry_names` and a target with `absent: all` are for bundled functions only. The loader refuses a plugin of an admin folder that uses one, and `scripts/check-plugin-scripts.py --operator <plugin folder>` reports it, also when the value is quoted. Mark the function `on_a_service: listed` and take the value as a checked argument.
- The live tests of Krönika and the forecast proof stop at once, in one line, on a machine with a system tool policy file.
- The `tumult` image runs on `debian:bookworm-slim` in place of the full Rust image, with no compiler and no package lists. It holds a Debian package for each program the bundled tools start: `docker/image-programs.toml` names the package of each, and says why a program is not there (k6, oha, Pumba and the Kafka tools are not in Debian). The plugins page shows the table. The image now also has `dig`, `host`, `mysql`, `ip`, `tc`, `iptables`, `ping`, `openssl`, `redis-cli` and `stress-ng`.
- The `tumult` and `tumult-mcp` images run as the user `tumult` (10001), not root. `tumultd` stays the user `kronika` (10001). In the compose files `tumult-mcp` and `tumultd` have a read-only root and write only their volumes and `/tmp`. The lake of `tumult-mcp` is in `/home/tumult/.tumult`: `docker/docker-compose.tumult.yml` mounts the volume `tumult-store` there, in place of `/root/.tumult`.
- `tumult-mcp` joins the group of the Docker socket (`DOCKER_SOCKET_GID`, which `make demo` sets in `.env`). A one-shot job, `tumult-mcp-volumes`, gives the volumes of `tumult-mcp` to its user at each start, so the volumes of an older stack, which root wrote, keep working.
- The policy files in the `tumult-mcp`, `tumultd` and labs images are owned by root with mode 0644, whatever the umask of the checkout.
- `docker/image-programs.toml` also says which plugins the stack of each image runs: every plugin in `tumult` and `tumult-mcp`, `tumult-rehearsal` in `tumultd` (Krönika), `tumult-db-postgres` in the labs image. A test checks that each image holds the programs of those plugins, or says why not, and that the experiments of each stack name only those plugins. The plugins page shows it.
- The test targets of `make up-targets` are the compose project `tumult-targets`, not `docker`, the name of the folder. Each container keeps its name, such as `docker-postgres-1`. `make up` and `make up-targets` stop the targets of the old project first, and keep their data volumes.
- The proofs, `demo/proof/validate.py` and `make dashboards` follow the port settings of `.env`, read by one helper, `scripts/proof/ports.py`.
- The image proof takes the newest release of `CHANGELOG.md` as its default `PROOF_TAG`.
- CONTRIBUTING.md has the release order: `install.sh`, the image scans and the scan of the whole history run before the tag.
- Docs: the pages on architecture, the labs, autopilot, execution bindings, load testing, script plugins, rehearsals, security and agents say it with tables, worked examples and diagrams, not long prose.
- Docs: the autopilot guide lists the 15 rules of the safety gate.
- Docs: the README and the landing page tell three stories: the learn labs, the way from an SLI to DORA evidence, and how Tumult stays safe. They have less text, a picture for each story and one link to go deeper. The service tables of the README fold.
- Docs: the diagrams of the evidence loop, the labs and the path from SLI to DORA have shorter labels that stay inside their boxes. On a phone a diagram of the landing page scrolls sideways at a size you can read.
- `tumult init`, `tumult new --from starter` and the MCP tool `tumult_create_experiment` write a starter that works with nothing but Tumult: a steady state, a fault, a probe during it, the repair and a rollback, on a file in the folder of the run. The old one held three process steps, which the tool policy refuses.
- Every shipped example, GameDay, demo experiment and template runs with no tool policy file, except the three that run commands over SSH. `redis-chaos`, `api-malformed-input`, `api-saturation`, `checkout-ramp-k6`, `mysql-chaos`, `network-latency`, `pg-cpu-stress` and `pg-mem-stress` use tools of Tumult in place of a shell. `network-latency` and the template `net-latency` need root: start `tumult` with `sudo`.
- The template `net-latency` takes `delay_ms` in place of `delay`.
- The stress steps of the examples use the default stress image. `stress-container` does not pull an image of the operator that is on the machine already.
- The demo policy lists the three SSH commands of `demo-ssh`, so the Tour and `make demo-check` run it.
- `tumult_autopilot_respond` needs the approver role, as `POST /api/runs/{id}/approve` does.
- With `TUMULT_DAEMON_URL`, the MCP server over HTTP needs a token for every request, on loopback too. It asks the daemon with no proxy and no redirect, and refuses a daemon that is not over HTTPS unless it is on loopback or `TUMULT_DAEMON_INSECURE=1` is set. A shared token of the form `kro_` stops the start beside a daemon.
- Over HTTP the `Authorization` header names the caller of the MCP server; a token in `_meta` does not change it. A request with a token that names no one gets 401 before a session opens.
- Over HTTP the rate limit of the MCP server is per caller, not per session, and the requests that open a session count.
- The tour and `make demo-check` call tumult-mcp as the user `demo-tour`, an operator. `lab-setup` makes its token for MCP on the first start, keeps it on the next ones, and makes a new one when fewer than 30 days are left.
- `deploy/k8s/tumult-mcp.yaml` and `deploy/systemd/tumult-mcp.service` point the MCP server at the daemon, and name no shared token. Kubernetes needs the secret `tumult-mcp-daemon-token`, for the journals the server sends.
- `docker/docker-compose.tumult.yml` starts no daemon, so its server only reads. Name a daemon with `TUMULT_MCP_DAEMON_URL`, and turn the shared token off with an empty `TUMULT_MCP_TOKEN`. Agentic QE takes a token of a user from `AQE_MCP_TOKEN`.
- Tests that failed once on a busy machine now wait for an event, read a recorded time or count processor time. None takes a port that it let go before. `tumult-test-utils` has `until`, `unused_addr`, `take_interrupts` and `cpu_time_of` for this.
- The lake moves to schema v37: `approval_requests.tools` and `binding`, `requested_by`, `approved_by` and `break_glass_by` in `experiments`, and the table `experiment_drafts`. A request that waits from an older version keeps its pin, and its approval binds the tools of that moment.
- A plan, a configuration value or a secret that changed after the approval no longer ends the run `failed`: the run waits for a new approval.
- The daemon judges a plan before it asks a person for it: `POST /api/runs/validate`, `POST /api/runs`, `POST /api/gamedays/validate` and the start of a campaign refuse a plan with a step the tool policy refuses, an unknown plugin or a missing program, and name each rule in `refusals`. An approval and break-glass of a run that could not start get the same 422, and the run keeps waiting.
- A campaign of the daemon judges every experiment before the first one starts.
- `tumult run`, its `--dry-run` and `tumult gameday run` refuse a missing program of a step or the load before the first fault, for a GameDay before its first experiment.
- `tumult gameday run` and the daemon check a GameDay with one function, so `tumult gameday run` refuses a GameDay with no experiments too.
- k6 starts from a private copy of its admin folder, for a `load:` block and for `k6-start`: the files that run are the files the approval binds. The folder holds at most 2000 files and 64 MiB, and a script imports or opens only files of it.
- The daemon refuses the import of a journal, or of a GameDay, with the id of one of its own runs, in any state of the run. A run has the id of its evidence from its start.
- Break-glass is refused on a run that an approval on record can start already, and for an admin with environment scopes on a run without an execution binding.
- `POST /api/runs/{id}/stop` answers 409 with the state of a run that ended at the same moment, or that waits for its rollback. It answered 500 before.
- The shared k6 load of a GameDay on a service starts from a private copy of its folder too.
- A rejected run names no approver.
- When k6 or oha is not found for a `load:` block, `tumult run` and `tumult gameday run` name the folders Tumult looks in and the setting that names the program, `TUMULT_K6_BINARY` or `TUMULT_OHA_BINARY`.
- An imported journal keeps no names of who asked for its run and who approved it.
- The topology import has limits, the same for `tumult topology import`, `POST /api/topology` and `tumult_topology_import`: 2 MiB, 5000 services, 20000 dependencies and 255 characters for a text. An empty name and a hidden character are refused. The API answers `413` to a file that is too large.
- `tumult topology suggest` leaves out calls whose names an import refuses, and says how many. A comment at the top names each declared text that an import no longer takes, and each limit the file is over. A declared service always stays in the file.
- The answer of the MCP server to a request over 2 MiB names the limit and the way out: a path in the workspace.
- The OpenTelemetry example (`examples/otel`) joins the network of the demo and sends to `tumultd:4317` there. Start the demo first.
- `make demo` and `install.sh` show the passwords of the demo on a terminal only. In a log or a pipe they name the file and the key.
- The `report` job of the demo runs as the user of the image, not as root. A short job with no network, `report-folder`, opens `demo-out/` for it.
- A token for MCP opens ten read routes of the API besides `GET /api/mcp/principal` and `POST /api/runs`: they are listed in the HTTP API reference. It opens no other.
- MCP: `tools/list` is shorter. Each tool says in one or two lines when to use it and when another fits better, and the output schemas hold names and types only. Names and arguments are as they were.
- MCP: `resources/list` answers a user with environments too: it shows them the facts, and no file of the workspace. `resources/templates/list` is no longer empty.
- A write to the lake waits up to 10 seconds for other processes that read it, where it gave up after 0.15 seconds. A running `tumultd` is still named at once.
- Two commands that each write one thing into a lake, such as two imports, wait for each other. A command says so with the word `short` in `lake.duckdb.lock`; an older version ignores it.
- When the connection of `tumultd` to its lake breaks, the daemon opens it again without holding up its other work, and gives up after 10 seconds.
- When `tumult_run_experiment` could not store its run, the first line of its text says so, with the path of the journal and the commands that store it. It says too that coverage does not count the fault of a run stored that way.
- The risk scan, the Star Map and the page of a DORA article let go of the lake before they compute their answer.

### Deprecated

- The shared MCP token (`TUMULT_MCP_TOKEN`, `TUMULT_MCP_AUTH_CONFIG`) over HTTP: in this release it reads only, and the server warns once at the start. Every other tool refuses it and says how to make a token for MCP. It goes in the next release.

### Removed

- Tumult no longer reads script plugins from `./plugins`, `~/.tumult/plugins` or `TUMULT_PLUGIN_PATH`. A set `TUMULT_PLUGIN_PATH` gives one warning that it is no longer read. To move a plugin of your own: run `tumult tools allow-plugin <folder>` for its folder, as the admin who owns the tool policy file (for the daemon or MCP, add `--policy <file>` with the file of the operator). Run it again after each change of the plugin. A plugin of your own is its folder alone: keep the checks it loads, such as its own `lib` folder, inside its folder.
- The demo stack no longer reads `TUMULT_MCP_TOKEN`, and `make demo` no longer writes it. Your own client of the demo server needs a token of `make mcp-token`. You may delete the old line from `.env`.

### Fixed

- A GameDay file whose shared `load` breaks a rule of the load of an experiment, such as `max_rps: 0`, no users or a ramp longer than the run, is refused with the same words. It was taken before.
- GameDays no longer take the place of experiments in the list of `GET /api/registry`, which holds 500 files and 500 drafts, each with a share of its own.
- The lock file of the lake is opened only when it is a plain file: a link or a pipe in its place is refused, and no longer followed or waited for.
- A long read that joins a short one on the lake says so to the next writer, and the refusal of the writer gives the right advice.
- `tumult_autopilot_notify` holds the lake for its one write only.
- An answer over MCP says once that a list was cut, also when it was cut twice.
- The Collector of the OpenTelemetry example (`examples/otel`) and the one of `docker/docker-compose.kronika-collector.yml` listen to other containers. They listened on localhost of their own container, so what an app sent was lost.
- The approval of a tier T3 run that a person asked for works. It answered 422 for every such run, so only break-glass could start one.
- A run whose approval came while the run queue was full starts with the next **Approve** of the same person.
- An approval whose request was rejected, used or expired in the meantime answers 409 with the reason. It answered 200 with the state `pending_approval`.
- `k6-stop` checks on every system that the process of its PID file is k6 before it stops it. On macOS it stopped whatever process had that id.
- CI: the code scan runs again. Both CodeQL steps use the same version, and Dependabot now moves them together.
- `tumult tools allow-step`, `allow-host` and `allow-plugin` refuse to write `~/.tumult/tools.toon` while `/etc/tumult/tools.toon` is there, and name the system file. The CLI reads only the system file then, so an entry in the home folder did nothing.
- An experiment that the scaffold or a risk recommendation writes keeps the arguments of each step in one order, so writing it again gives the same text and the registry finds the same definition.
- The Pumba actions give `pumba` its options in the order it reads them: `netem --duration 8s --interface eth0 delay --time 100 ...`, `stop --duration 30s --restart`. The `-d` before the command was not an option of Pumba. A failed Pumba keeps its error output, cut to 4000 bytes, for the journal.
- A frozen stand-in worker of `tumult-rehearsal` ends when its area is removed, even when the freeze step was killed. When a run ends, the executor ends every session a bundled script of the run started: the worker of `tumult-rehearsal` and the workers of `tumult-timewarp` `entropy-drain` and `rng-pressure`. It also ends what such a session left when its leader is gone.
- `tumult-rehearsal` `move-file` no longer moves a file into a folder.
- `tumult-rehearsal` matches its worker by the exact folder of its area, and its file actions refuse the names the worker keeps, such as `worker.pid`.
- The DR lessons take only the standby as the new server, the resilience GameDay waits until the shop calls only what the run tests, and the slow third party lesson reads a payment block with no fallback count as no fallback, as the lab helpers did.
- A lab asks `tumult tools check-host` whether the system tool policy lists its targets, and names a missing one with the command that adds it.
- `tumult-rehearsal` `set-line` counts every line it replaces before it writes, so the 1024 MiB bound of a run holds exactly.
- The reader of a `tumult-timewarp` worker names the script of the run, so the end of the run ends it also when its leader was killed alone. `stop-entropy-drain` signals only a group it finds running the worker of its own run, never a stale id from its file.
- `tumult-loadtest` `k6-start` starts k6 in a session that a small wrapper leads and claims for the run. k6 is a member of the session, and the end of the run ends it, also when only the wrapper was killed and also for a script from a load folder. `k6-stop` signals only that session, never a process because its command line holds k6.
- A bundled script claims a session with the start time of its leader. When a run ends, the executor ends the processes it finds in a claimed session by their session id, while the pid of the claim is that leader or gone, so a pid the system gave again is not signalled.
- The tool policy reader and `tumult tools allow-function` refuse a `service_functions` entry that can never match: a value on a function that binds none, `every-address` on a function no step of which reaches every address, a value outside the pattern of the bound argument, such as `drop-database:Orders`, and the same entry twice. Each refusal names the form that works. `allow-function` says when an entry is already listed.

- A draft of `tumult recommend` sets every argument the plugin says it needs, and gives a bounded number its least value, in its method and in its rollbacks. An action or a rollback a person must confirm, such as `drop-database`, gets no draft, and a note says why.

### What a lab author must change

- Write a control call as a `tumult-http` `send` with `headers: authorization: "Bearer ${secrets.lab.control_token}"` and a `secrets` block that reads `LAB_CONTROL_TOKEN` (`type: env`). Give the lab's own target as a lab value that opens the URL, such as `url: "${shop}/admin/fault"`.
- On the CLI, a request that carries the token goes only to a host of the tool policy. List your target with `tumult tools allow-host`, or give the lab its `targets` so it does that for each run.
- A check that read a printed word reads a value of the body now, such as `step.<name>.body.server` with `equals`, or a count with `at_least`.
- A tolerance that matched a printed status (`^200$`) matches the line of `tumult-http`: `"status":200\b`.
- A step that still runs a program needs an exact `allow_steps` entry in the tool policy.
- A wait that runs out of time now fails its step, where a helper printed a word such as `still-up`.
- A demo step that worked on files under `/tmp` uses `tumult-rehearsal` in the folder of the run. Files do not last from one run to the next.

### What a daemon operator must add after upgrade

- On a daemon or MCP server, a marked bundled function runs only when the tool policy lists it under `service_functions`. These functions drop data on purpose or act on the host of the service: the `tumult-network`, `tumult-process` and `tumult-stress` actions, the clock and entropy actions of `tumult-timewarp`, the broker faults of `tumult-kafka`, `tumult-db-postgres` `backup`, `drop-database`, `restore` and `exhaust-connections`, `tumult-db-redis` `flush-all` and `flush-db`, `tumult-loadtest` `k6-start` and `k6-stop`, the load and worker actions of `tumult-rehearsal`, the proxies of `tumult-net`, the `tumult-windows` actions, `tumult-kubernetes` `delete_pod` and `delete_network_policy`, and `tumult-cloud` `aws_ec2_terminate_instance`. The production guide lists each one. Add each one your runs need with `tumult tools allow-function <plugin/function> --policy <file>`. The CLI needs no entry.
- An entry says exactly what it allows. `drop-database` and `restore` take one entry per database, `tumult-db-postgres/drop-database:<database>`; the plain entry is refused. Add it with `--for <database>`.
- A template that the MCP server or the daemon serves runs a marked function only under its entry too. The CLI reference names the entry of each such template.
- The Krönika image reads `docker/policies/kronika.toon`, which lists the functions of its experiments. The demo and labs policies list theirs: the demo now lists `tumult-db-postgres` `backup`, and `drop-database` and `restore` of the database `orders`, the `tumult-net` proxies with the port the proxy of `demo-net` listens on (`127.0.0.1:18080`, now on the loopback), and `tumult-timewarp` `rng-pressure` and `token-ttl`; the labs list `backup`, and `drop-database` and `restore` of `orders`.
- A step on a service that leaves out a target whose absence reaches every address (`add-latency`, `block-dns`, `network_blackhole`) runs only under the entry `<plugin>/<function>:every-address`. The plain entry allows such a function only with a target that `targets` lists. A `targets` entry `any-address:<plugin>/<function>` is refused with the `allow-function --for every-address` command to use instead.
- `tumult recommend` cleans run titles from the lake before it puts them in its text, its JSON and the agent prompt.
- The rollback of `tumult-network` `redirect-dns` in a built experiment is `redirect-dns-rollback`, not `block-dns-rollback`.
- A tool policy file the operator names (`--tool-policy` or `TUMULT_TOOL_POLICY`), or `~/.tumult/tools.toon` for the CLI, was ignored without a word while `/etc/tumult/tools.toon` was there. Now the daemon, the MCP server (stdio and HTTP), `tumult run`, `validate` and `tumult tools` stop with an error that names both files and says that only the system file rules. The operator stops naming the other file; a CLI user asks the admin to move the entries, then removes the home file. `--policy /etc/tumult/tools.toon` still works in that state. A folder at the path of the system file is an error of its own.
- A script step whose program is missing said "not on the system path" and stopped mid-sentence. It now names the function and the programs. On the CLI it names the folders Tumult looked in; on a daemon or an MCP server the caller learns no folder of the host, and the log line `plugin.programs.missing` names them.
- The refusal for a step of a service that sets a setting of the operator named `TUMULT_KAFKA_DIR`, which nothing reads. It now names `TUMULT_PUMBA_IMAGE`. A test checks that each `tumult tools` command a refusal names exists and that each variable it names is read.
- Over MCP, a broken tool policy file was reported as a refused journal path. The caller now learns which file (the system file or the file the operator names), the rule it breaks and, for a file that is not valid, its line. Never its path or its text. The log line `tool_policy.not_taken` names the file in `file.path`, at each start too, and its `error.message` holds no word of the file.
- `tumult tools allow-function` refused a marked function of a plugin in an `allow_plugins` folder ("is no bundled function"), though a refusal told the operator to run it. It now takes it.
- A `service_functions` entry that names a bundled plugin and a function it does not have, such as `tumult-db-redis/flush`, is refused with its line. For a plugin of an admin folder, the daemon and the MCP server log `tool_policy.function_unknown` at start when no plugin of the policy holds the function.
- A plugin of an admin folder with the name of a plugin of Tumult, native or bundled, is refused by the loader and by `allow-plugin`, so `allow-function` can no longer write an entry that the reader then refuses.
- On a new SigNoz, which has no account, the import of the dashboards stopped with 22 errors. It now stops at the first refusal and says in one line what to do. `make demo` reads `SIGNOZ_EMAIL` and `SIGNOZ_PASSWORD` from `.env`, so once they are set each start imports the dashboards. The password is never printed.
- k6 sent no metrics over OTLP: Tumult set `K6_OTEL_EXPORTER_OTLP_ENDPOINT`, which k6 does not read, and the load of an experiment gave k6 no output. Now the load of an experiment and the `k6-start` step give k6 the output `opentelemetry`, `K6_OTEL_EXPORTER_PROTOCOL=grpc` and the host and port of the endpoint in `K6_OTEL_GRPC_EXPORTER_ENDPOINT`, with no TLS for an `http` URL. The load of an experiment sends to `OTEL_EXPORTER_OTLP_ENDPOINT`, `k6-start` to its `otel_endpoint`. k6 gets no header and no path.
- demo-app ignored SIGTERM, so `docker stop` and a shutdown of the host killed it after the grace period. It now stops at once with success.
- The demo SSH key goes to the user of `tumult-mcp`, which reads it.
- `tumult-rehearsal`: the steps that write files work on macOS, which has no `flock`, no `du -b` and no `mv -T`.
- The steps of script plugins run on a host or in a container whose `/tmp` is mounted with `noexec`. Before, each program of a step ended with `Permission denied`.
- The user of each image can open the folder of its tool policy.
- In the demo, a run over MCP with no `journal_path` works: the server can write at the top of its workspace. The tour and an agent of `make mcp-token` need it.
- The examples with a Pumba step give it 120 seconds. The first step on a machine downloads images, and that went past the old limits of 10 to 20 seconds.
- `scripts/lab-check.py` takes no arguments and says so. It deletes the data of the demo, so `--help` no longer starts it.
- Two runs that start at the same moment no longer fail a script step with "Text file busy". Tumult writes a small file for each program a script may start. A program that another run started in that moment kept the file open, and the system then refused to start it.
- `tumult-mcp --port 0` and `--health-port 0` take a free port of the system, and the log lines `mcp.server.listening` and `mcp.health.listening` name it. The allowed origins hold that port. The server says that it listens once it does: before, the line came first, also for a port that was taken.
- `tumultd` takes port 0 in `KRONIKA_OTLP_GRPC_ADDR` and `KRONIKA_OTLP_HTTP_ADDR`, sends its own telemetry to the port it got, and names both ports in the new log line `daemon.listening`.
- A load with oha and an agent CLI start only while no other program is being written or started, so neither keeps a file busy that a step is about to run.
- A run that starts at the moment an admin changes the tool policy file with `tumult tools allow-step` is no longer refused: Tumult reads the new file.
- The digest of the arguments in the audit line `mcp.tool.audit` no longer depends on the order in which a client sends them.

### Security

- The scan of the whole history for secrets passes. It stopped on the made-up tokens of one test in two old commits; `.gitleaks.toml` names those commits and that file.
- Only the operator names what a plugin starts. A step that gives `k6_binary`, `kafka_dir`, `faketime_cmd`, `target_cmd`, `pumba_image`, `stress_image` or the `image` of a Kubernetes fault is refused before the run. The message names the variable to set in the environment of Tumult. The images of the Kubernetes faults have two new ones, `TUMULT_K8S_NETEM_IMAGE` and `TUMULT_K8S_STRESS_IMAGE`.
- A container name of `tumult-pumba` that starts with `-` is refused, so Pumba cannot read it as an option.
- `k6-stop` removes a PID file only when `k6-start` wrote it.
- A test refuses a bundled script that starts a program, an image or shell code that an experiment names.
- Every MCP tool refuses an argument it does not know, and names it. Before, the argument was dropped and the tool ran.
- A GameDay file and an autopilot policy run over MCP can only name files in the workspace, links included. `tumult_gameday_run` makes the plan check and the requirement check of `tumult gameday run`, and `tumult_gameday_create` refuses a line break in a name.
- No MCP tool writes over the lake or a file DuckDB keeps next to it.
- An agent CLI that the MCP server starts gets no token or password of the server. It starts in an empty folder, and the programs it starts end with it.
- Every MCP tool a viewer may call reads the lake of the server, and no other.
- Over HTTP the MCP server refuses a request to a host name it does not know, with a 403. Localhost, the address it binds and the hosts of `TUMULT_MCP_ALLOWED_ORIGINS` work. Name every other host your clients use in `TUMULT_MCP_ALLOWED_HOSTS` when you upgrade.
- The role of an MCP call comes from the token of that request. Before, two clients that shared one HTTP session could get the role of each other. Two such clients may also use the same request id at the same time, and each gets its own answer.
- On the daemon and MCP every HTTP step goes only to a host in `http_hosts`. On the CLI an HTTP step that carries a secret or a configuration value of type env does. Tumult knows which steps carry one from where each value of the run comes from.
- An HTTP step never reaches a link-local or cloud metadata address, and on the daemon and MCP never a loopback, unspecified or site-local address, unless its host is an exact entry of `http_hosts`. A wildcard entry lifts none of these rules and needs two labels after `*.`. An IPv6 address that holds an IPv4 address is judged by that address. Every address a name resolves to is judged, and the request goes only to a judged address.
- A placeholder in the function or in an argument name of a native step is refused before the run, and an error never names an argument a function does not take.
- `wait_until` waits at least 0.5 seconds between two checks, a step may not set a header the client sets or a header name that is not an HTTP token, and the body rules end within the time of the step.
- A `body_regex` is at most 1024 bytes and 4096 bytes compiled, and sees the first 64 KiB of the body, so its time is bounded. The tool policy refuses one past these limits before the run.
- Redirects are off unless a step asks. Each hop is judged again, and a step that carries a secret does not follow a redirect to another host.
- An entry of `cloud` allows the calls of its own function only. Each id a cloud step gives, and the AWS region, must be in the form its provider gives that id, less the characters that change a URL (`/ \ ? # % ; @ &`, white space, control characters, a part of only dots): a resource group in any script, a Chaos Studio experiment name as Azure allows it (letters and digits that are their own NFKC form, so no full-width, circled, zero-width or direction-mark character), a domain-scoped GCP project such as `example.com:my-project`, a zone as any Compute Engine name. Any other value is refused before the run, on every seat, and again before the call; the region also when it comes from `AWS_REGION`. The refusal names the argument, not its value. A template entry of `azure/chaos_start` names its parts in ASCII letters, digits and `. _ - ( )` only, so on a service a resource group or experiment with another character can not be started.
- A native step names only the arguments its function declares, on every seat; any other name is refused before the run with `` <plugin>/<function> takes no argument `<name>` ``. `tumult-cloud`, `tumult-ssh`, `tumult-kubernetes`, `tumult-net` and `tumult-windows` now declare their arguments, so `tumult discover` and the fault catalog list them. A step that gave a name the function never read, such as `seed` to `throttle_bandwidth`, is now refused: remove the name.
- The names of the arguments of a step are exact, on every seat: a step that gives one name twice in two cases, or a declared name in another case, is refused before the run. A tool run on a remote host by `run_tool` gets each host in the plain form the judge read.
- On a daemon or an MCP server, an entry of `http_hosts` for this machine names its port, as an entry of `targets` does; the service refuses a file with `localhost`, `[::1]` or a wildcard such as `*.dev.localhost` without a port, with the line of the entry. `allow-host` refuses to write such an entry into a file a service reads (the system file, or the file `TUMULT_TOOL_POLICY` names) and says the form that works, such as `localhost:8080`; into any other file it writes it with a warning. The CLI takes such an entry, as before. `ip6-localhost`, `ip6-loopback`, `localhost.localdomain`, `host.docker.internal`, `host.containers.internal`, `gateway.docker.internal` and `kubernetes.docker.internal` mean this machine too. A port in an entry or a URL is plain decimal, 1 to 65535. A URL needs `://` after its scheme: `http:host` and `http:/host` are refused on every seat. `allow-target` warns of an IPv6 range that holds only loopback addresses.
- A bad item of any list of the policy file is refused with its own line, in every form of the list: inline with commas, pipes or tabs, a table, or one item a line.
- `simulate-failover` of `tumult-db-redis` takes the arguments of `simulate-hang`, and its host is judged the same way.
- The compose files of `docker/` publish every port on 127.0.0.1. `TUMULT_BIND_ADDRESS` gives another address to the test targets, the MCP server, SigNoz, the Grafana stack and the optional collector. To reach them from another machine, set it.
- Krönika sends a content security policy with each page: no script runs but its own, and no other site can show it in a frame. Every answer of the daemon has `X-Content-Type-Options: nosniff`, and pages and reports have a `Referrer-Policy`.
- A report the daemon serves runs no script and loads nothing. A saved report holds a policy too, and the report of `tumult report` names its one chart script by its hash.
- The services of the demo stack drop every capability but the ones they need and can not gain new privileges. The demo app, its traffic and the collector have a read-only root. The debug pages of the collector are for its own container only. One service stays as its image is: SigNoz.

## [3.1.1] - 2026-12-17

This release brings the learn labs. The tour and four labs, for chaos,
performance and load, DR and resilience, open in one labs shell of the
demo stack, and `make demo` starts them with the rest. Each lab run lands
in Krönika as evidence of its own legal entity, Tumult Learning Lab, apart
from the demo firm. Each SLO now gives test advice from its error budget,
and the path from an SLO to the DORA evidence is in the product: a run
keeps the band of its SLO at its start and what it cost the budget, and
DORA, OSCAL and the testing year report cite both. A security pass scans
every change and every release image. The lake moves to v34. Read the
[3.1.1 release notes](docs/releases/3.1.1.md).

### Added

- The learn labs are in the demo stack. `make demo` and `install.sh` start the labs shell on <http://localhost:8088/>: the tour at `/tour/`, the chaos lab at `/chaos/`, the performance lab at `/perf/`, the DR lab at `/dr/` and the resilience lab at `/resilience/`. Its home page has three parts: the tour as the one first step, the labs, and Krönika. One experiment runs at a time across all the labs, and a lab that is busy names the lab and the lesson that runs. Every lab target is a service of the stack with no host port. See [Learn labs](docs/get-started/learn-labs.md) and [Open the learn labs](docs/get-started/open-the-learn-labs.md).
- The labs image, `labs/engine/Dockerfile`, takes `tumult` and its network helper from the image `tumult`, and adds oha 1.16.0 and the PostgreSQL 16 client, each checked against its SHA-256 pin before it is written.
- The tour, a lab of six lessons. They call the tools of tumult-mcp as an AI agent does: the first runs `tumult_discover`, `tumult_validate` and `tumult_run_experiment`, then says "Saved in Krönika" with a link to the run. Then it reads the run in Krönika, finds what to test next on the Star Map, runs a fault you pick from the parts of the demo, watches a guardrail halt a run, and follows one test from the error budget of an SLO to the DORA evidence of Demo Firm. The tour runs the files of `demo/experiments`, and its last lesson the worked example in `demo/kronika/experiments`. See [Take the tour](docs/get-started/take-the-tour.md) and [From SLO to DORA](docs/get-started/tour-slo-to-dora.md).
- The chaos lab asks for a prediction before a run: the objective holds, or it breaks while the fault is on. The lab saves it as the `estimate` block of the experiment, and the run panel says whether Tumult measured what you predicted (`analysis.estimate_accuracy`). Each lesson card shows its progress: Not started, Tried, Done or Locked. After each run there is one next step: the next lesson, the lesson again, or **Back to all labs**.
- The performance lab at `/perf/`, eight lessons on a small shop under load with oha, each open once the lesson before it is done: Measure a baseline, Find the slow tail with p99, Find a leak with a soak, Find the capacity of the shop, Load the shop during a fault, Catch a regression between builds, Set an SLO and spend its budget, and Read your runs as DORA evidence. A run shows the throughput, p50, p95 and p99, the failed checkouts, a bar for the p95 of each 2 second window, each objective and the journal checks. The regression lesson runs `tumult perf shop --baseline 1.0.0 --candidate 1.1.0` against Krönika and is done when the verdict is `regressed`. The last lesson reads the row of RTS 2024/1774 Art. 9 of Tumult Learning Lab. See [The performance lab](docs/get-started/performance-lab.md).
- The DR lab at `/dr/`, seven lessons on a Postgres pair, `lab-pg-primary` and `lab-pg-standby`, and an orders app, `dr-orders`, that writes to it: Back up and restore, RTO and RPO in depth, A missed target, A planned switchover, A failover after a crash, A drill by hand and Read it like an auditor. A run shows each step with the second it started and how long it took, the reads that start and stop the RTO clock, and each target it missed in plain words. In the drill by hand the lab enters a manual record in Krönika as `learner`, and `reviewer` verifies it. The last lesson plans the fix of the missed target in Krönika, then asks what the DR page and the DORA view show. A DR run that is stopped or fails ends with a check of the orders database, and restores the last backup when the run lost it. See [The DR lab](docs/get-started/dr-lab.md).
- The resilience lab at `/resilience/`, six lessons on the targets of the other labs: Payday failover (a crash of the primary under the load of the checkout), A slow third party, A timeout and a fallback, The GameDay, Read the evidence, and From budget to evidence. A run reads the RTO and the RPO, the failed checkouts of each window, what the outage cost the SLO of the checkout and how it reads against the duration threshold of RTS 2024/1772. The GameDay asks for a forecast of the RTO and the RPO, runs two experiments under one shared load, and lands on the GameDays page of Krönika. From budget to evidence reads the test advice of the SLO of the checkout, starts only a test the advice allows, and finds the run under Art. 25. Each lesson puts the shop, the pair and the teaching API back as it found them. See [The resilience lab](docs/get-started/resilience-lab.md).
- Each run of a lab in the demo stack is saved in Krönika, in the environment `lab`, and the lesson page says "Saved in Krönika" with a link to the run, or why not. The run page in Krönika has **Back to the lab** when a lab opened it. The standalone chaos lab on 8089 keeps its runs to itself (`--no-ingest`). See [See your lab runs in Krönika](docs/get-started/see-lab-runs-in-kronika.md).
- The demo org file has a second legal entity, Tumult Learning Lab (LEI `TMLT00LEARNLAB000165`, full framework), with the functions Checkout (the shop), Lab orders (the DR orders app and its pair, RTO 30 s, RPO 10 s) and Teaching API (the API of the chaos lab). Lab runs count for it, and the DORA view of Demo Firm stays as it is. The score tree puts each run whose title starts with `lab ` under the domain `lab`, team `learners`.
- `lab-setup`, a one-shot service of the stack, makes the lab users of Krönika: `lab-runner`, whose token the labs save runs with, and `learner` (operator) and `reviewer` (approver), who see the environment `lab` only. `make demo` writes `LAB_LEARNER_PASSWORD` and `LAB_REVIEWER_PASSWORD` to `.env` and prints the sign-in of `learner`.
- Each lab target has an SLO, and the lab checks each run against it with `tumult slo check` once the run ends: met, missed or nothing to judge, with the command, and the test advice of the run alone. `lab-setup` sends 14 days of made-up traffic for each lab SLO, with one bad day, saves the SLO and has `reviewer` make it active in the environment `lab`. So the SLO of the checkout reads care and the other two read room. A second start changes nothing.
- `make lab-reset LAB=<id>` starts one lab again from new: it removes the services and the volumes of the lab and starts them again. The rest of the stack keeps running, and Krönika keeps every run. Each lab page has a **Reset the lab** button that puts its targets back without a restart. **Reset the lab** does not start while a lab runs, and says to wait until the run ends. No lesson starts while a reset runs. See [Reset a lab](docs/get-started/reset-a-lab.md).
- `make lab-check`, the check of the learn labs. It starts the stack from nothing, runs the lessons that the lab table lists for each lab, with the right predictions, finds each run in Krönika, resets each lab, and checks that the DORA view of Demo Firm does not change with lab runs and that `learner` sees the environment `lab` only. Last, it walks the first-time journey in a browser, in both themes, at 1440 and 390 px. Set `LAB_BROWSER_PYTHON` to a Python with Playwright for that part.
- The lab table, `labs/labs.json`: one row for each lab, with its path, its services and volumes, its reset and the lessons `make lab-check` runs. The labs shell, `make lab-reset` and `make lab-check` read it. A broken table stops the shell with a message that names the problem.
- Lab kit: the lesson manifest `tumult-lab-lessons/v2`. A manifest names its lab, a lesson may need earlier lessons (`requires`), may run nothing (`kind: read`, with `reading` and `questions`), may call a lab target before and after its run (`before`, `after`), may run a GameDay file, and has its own time limit (`timeout_s`, 45 s by default, up to 3600 s). A v1 manifest is refused with what to change. The kit keeps the progress of each lesson through a reload and a restart, and a locked lesson says what to finish first. Lesson checks read the run's own journal: its status, the hypothesis before and after, the rollbacks, the load, the RTO and RPO, each objective, the windows of the load during an outage, what the run cost an SLO, the result of `tumult slo check` with its test advice, and the facts of a GameDay. The format is in `labs/kit/README.md`.
- Performance lab shop: build 1.5.0, which is build 1.4.0 with a breaker. After 3 calls in a row that fail or time out it answers the fallback at once for 5 seconds, then tries one call again. `SHOP_PAYMENT_URL` names a payment provider that a build call may pick instead of the downstream (`{"build": "1.5.0", "downstream": "payment"}`), and a build call can turn the downstream on or off (`"downstream": true`). `SHOP_DOWNSTREAM_MODE=off` starts a shop with a downstream it does not call yet.
- Test advice from the error budget. Each SLO gets a band, room, care, protect or freeze, with a plain reason, from the budget left in its window and the burn rate of the last whole day. By default: room at 50 % left or more and a burn rate of 1 or less, care under 50 % or over burn 1, protect under 20 %, and freeze when the budget is spent or the burn rate is 14.4 or more. An SLO file may set its own thresholds under `policy:`, and `tumult slo export` and `import` keep them. A retired SLO gives no advice and says so. See [From SLO to DORA evidence](docs/concepts/slo-to-dora-evidence.md).
- `GET /api/slos` and `GET /api/slos/{id}` give `test_advice` for each SLO: `band`, `reason`, `budget_left` and `burn_rate`. `tumult slo check` prints the advice, and `tumult slo check --json` prints the check as one JSON object.
- A run that names an SLO keeps the band the SLO had at its start: in the journal (`advice_at_start`) and in the lake (`run_slo_impacts.band_at_start`). `tumult run`, `tumult gameday run` and the MCP tools ask the daemon of `TUMULT_DAEMON_URL` for it, with the token of `TUMULT_DAEMON_TOKEN`, else read the lake. A run that cannot read the budget keeps no band, says why, and runs.
- A scheduled run of an active SLO in freeze is held when the policy of the SLO sets `freeze_holds: true`: the daemon does not start it, moves the schedule to its next time and logs `schedule.run.held`. A run a person starts is never held; `tumult run` warns in freeze.
- Krönika: the SLO pages lead to tests. The SLO list shows the test advice of each SLO with its reason. The page of an SLO shows the advice under the budget, a table **Tests of this SLO** (date, experiment, verdict, band at start, budget burned) and **Test this SLI**: the experiments that named the SLO, or the guide on naming an SLO. The **SLO budget** panel of a run shows the band at start.
- `GET /api/slos/{id}/runs`: the runs that named an SLO, newest first, with `limit` (50 by default, at most 500). `GET /api/experiments?slo=<id>` keeps the runs whose objectives named the SLO, and the Experiments page shows it as a chip that clears it.
- DORA evidence cites what a test cost an SLO. The testing rows of Art. 24 and Art. 25 cite each run that named an active SLO with the SLO, the band at its start and the share of the budget it burned, in `GET /api/dora/{article}` and in the evidence drawer of the DORA view. The OSCAL results cite the same with the props `slo-id`, `band-at-start` and `budget-burned`. Draft and retired SLOs are not cited, and the citation changes no value and no status of a row.
- The testing year report (R6) has a section "Service level objectives": each active SLO of the function with its attainment, budget left and test advice, and the tests of the year that named it.
- A worked example in the Krönika demo, `demo/kronika/experiments/api-worker-jobs-slo.toon`: a 3-second freeze of api-worker whose objective names the SLO `api-worker-jobs-availability` and cites `dora.art25.1`. The last lesson of the tour runs it. `make demo-check` walks the same path on the live stack.
- The images `ghcr.io/mwigge/tumult`, `tumultd` and `tumult-mcp` of each release are built for linux/amd64 and linux/arm64, so a Mac with Apple silicon pulls an image of its own kind. `scripts/check-image-platforms.py` checks that a published image has each platform.
- `make demo` pulls the images of tumult, tumultd and tumult-mcp when the clone is a release (`HEAD` is the tag of the version in `Cargo.toml`, and no file is changed), and builds only the other images. Any other clone builds every image, and so does `TUMULT_BUILD=1 make demo`. `make demo` says which way it goes, and why. `install.sh` follows. See the README parts "Pulled or built" and "A slow or blocked network".
- Each release has the standalone chaos lab as `tumult-chaos-lab-v<version>.zip` and `.tar.gz`, the lab and the lab kit it builds from, with their checksums in `SHA256SUMS.txt`. Unpack it and run `chaos-lab/start.sh`. CI fails when the lab pins a Tumult more than one release behind.
- Docs: a section Learn labs with a page for each lab, pages for the lessons of the performance, DR and resilience labs, troubleshooting and where a lab run goes; [Your first hour with Tumult](docs/get-started/first-hour.md), one path from `make demo` to your first chaos lesson and its run in Krönika; and the concept page [From SLO to DORA evidence](docs/concepts/slo-to-dora-evidence.md). The lessons show pictures of the live stack.
- `scripts/proof/memory/measure.sh` reads `docker stats` after a settled `make demo`. The README table "What the install starts" has a column **Measured use** for it.
- Each host port of the demo stack is a setting of `.env`, with the port it had as its default: `DEMO_POSTGRES_PORT` (5433), `DEMO_APP_PORT` (8080), `DEMO_SSH_PORT` (2222), `SIGNOZ_PORT` (3301), `COLLECTOR_METRICS_PORT` (18888), `TUMULT_MCP_PORT` (3100), `LABS_PORT` (8088), and `KRONIKA_HOST_GRPC_PORT` (14317) and `KRONIKA_HOST_HTTP_PORT` (14318) as before. The addresses that `make demo` prints, the import of the SigNoz dashboards and `make demo-check` follow them. `.env.example` and the ports table of `demo/README.md` name each one.

### Changed

- The standalone chaos lab on port 8089 runs Tumult 3.1.0, pinned by version and by checksum for each architecture. A fault run reads `deviated` in its journal, as the verdict of the lab does. The chaos lab alone and at `/chaos/` in the shell share one lesson package.
- The chaos lab checks more than the status of a run: each lesson also checks that the baseline held and that both rollback steps ran without a failure, and the run panel lists each check with its value. A failed rollback now fails the run.
- A lab experiment must set `target.environment: lab` and have a title that starts with `lab `. The experiment of the chaos lab has the title `lab chaos <fault> on the teaching API` and the target `chaos-target`.
- With `TUMULT_DAEMON_URL` set, the MCP tool `tumult_run_experiment` sends its journal to that daemon, also when the lake of the server is free, and never writes that lake. `tumult_gameday_run` sends each run of the day too, and its report has a line `Ingestion #N: ...` per run. Without the URL both work as before. An empty `TUMULT_DAEMON_URL` is no daemon, as for the CLI.
- A GameDay that `tumult gameday run` stores is in the environment that every experiment of it names in `target.environment`, so a user scoped to that environment sees it.
- The autopilot gate has a new veto rule, `slo.no_freeze_hold`, and now checks 15 rules. An approval of tier T3 refuses a run when an SLO the run names is active, in freeze, and sets `policy.freeze_holds: true`. The 422 answer names the rule and the SLO, the run keeps waiting, and the daemon logs `approval.run.held`. Break-glass still starts it.
- Krönika: a user scoped to some environments who names no legal entity gets the DORA view of the first legal entity it has a function of. The user `learner` got an empty view of Demo Firm before.
- The functions of Demo Firm in `demo/kronika/org.yaml` name their legal entity (`lei`), since the file declares two. The register of information of the demo (B_06.01) lists the three functions of the lab too.
- The seed of the Krönika demo skips an experiment that names an SLO: the SLOs are saved after the suite.
- The memory limits of the demo stack add up to 11.4 GB, 7.4 GB with `SIGNOZ=0`. `make demo` warns when Docker has less.
- Before it builds, `make demo` checks for Docker Buildx and says what to install. Its last lines say to open the labs shell and take the tour.
- Every image build reads Debian over HTTPS, not plain HTTP on port 80, and tries a download that stalls for 30 seconds again, up to 5 times.
- The lake moves to schema v34. Step 34 adds `run_slo_impacts.band_at_start`, NULL on the rows kept before.

### Fixed

- `tumult slo check` reads the probes by the same rule as `tumult run --slo`: the probes of `--probe`, else the probes of the objectives that name the SLO, else the probes its operations name, else every probe. Before, the check of a run that named an SLO saved in Krönika found nothing to judge (exit 4) unless `--probe` named the probe again.
- The page of an SLO shows an alert state on daily counts: "quiet", or "may fire" with the burn rate of the long window. Before, both alerts always said "needs counts finer than a day". `GET /api/slos/{id}` gives `long_burn_rate` for each alert, and the column of the rate an alert fires at is named "Fires at".
- Star Map: the drawer of an SLO shows its status, objective, attainment and budget left, and the `slo` field of an SLO node holds them. It was always `null`, and the drawer said "0 runs".
- DORA: an SLO in the evidence drawer of Art. 10(2) and Art. 17(3)(a) links its page, and the feed line `slo` links the SLOs page.
- The DORA view no longer counts the spans of a run as telemetry of a service. A script step sends a `script.execute` span under the service of the runner, so `tumult` showed up as a service with no function in the readiness of every legal entity. Stored lakes read right at once; nothing is migrated.
- Krönika, DORA view: the column **Evidence** opens the evidence of every row that holds a record. It named the best record of the weakest function, so a row whose weakest function held none had nothing to open. The status and the gap of a row do not change.
- The standalone chaos lab ran Tumult 2.22.0, which refused the `target` block of the lesson experiments, so every run failed.
- A run that the chaos lab refuses says why, such as "The chaos lab is running the lesson Slow responses. Wait until it ends, or stop it there.", not "The engine is unavailable or another experiment is active".
- Performance lab shop: a build call under load no longer fails requests. The new build serves on the same socket, so a client waits instead of being refused. The shop also holds a burst of 128 new connections, not 5.
- `install.sh` works with the newest stable Rust. A deprecation warning of Rust stopped the build, because the workspace denied every warning. CI still denies warnings on Rust 1.92.
- `install.sh` with `TUMULT_SKIP_DEMO=1` starts no container and needs no Docker.
- `make demo`, `make demo-reset`, `make demo-check` and `install.sh` check every host port of the stack before they delete or build anything. A port that a container of another project or a program on the machine holds used to end the start at its last step, after a reset had deleted the data and a build of half an hour, with the stack half up ("Bind for 127.0.0.1:5433 failed: port is already allocated"). Now the start stops at once, with one message that names each taken port, what it is for, what holds it, and the fix: `docker stop <name>`, or a free port in `.env`. The ports come from the compose config of the start, so a port set in `.env` is the one checked. The start moves no port by itself, but Krönika to 24317 and 24318 when another container holds 14318, as before. A troubleshooting entry, "A port is already allocated", is in `demo/README.md` and in "When a lab does not work".

### Security

- `make demo` writes a random `TUMULT_MCP_TOKEN` to `.env` when it has none, also for an `.env` of an earlier start. tumult-mcp, which mounts the Docker socket, no longer takes the public default token `tumult-demo`, and the demo compose files need the token. The labs get the token of tumult-mcp, never the bootstrap token of Krönika, and hold no token of `reviewer`.
- `reviewer` makes the lab SLOs active with a token that lives five minutes, is never written and is revoked at once. The token of `learner` that `make lab-check` uses ends after ten minutes and is revoked when the checks are done.
- A Security workflow on every pull request and on main: gitleaks over the new commits (the whole history each week), CodeQL over the Rust, TypeScript and Python, pip-audit over every requirements file, and zizmor over the workflows. Each week it scans the published images with trivy. CI also runs npm audit over the web UI, the lab pages and the diagram tools.
- The release scans each image with trivy before it is tagged, and stops on a known flaw of high or critical severity that has a fix. It ships a CycloneDX SBOM of the source and of each image and platform, with their checksums in `SHA256SUMS.txt`. A release restores no cache.
- Every workflow starts with read access only. A job that must write asks for it by itself. No checkout keeps its credential but the one job that pushes. Dependabot auto-merge checks the author of the pull request, not the last actor. Dependabot proposes npm, pip and base image updates each week, seven days after a release. The Cargo Deny job checks the advisories of the demo crates too.
- Dependencies past known flaws: rustls 0.23.49, rustls-webpki, webpki-roots and ctutils in the demo app and the demo traffic; event-listener, quinn-proto and quinn-udp in `Cargo.lock`; filelock 4.3.0 in forecastd; flask 3.1.3 in the OTel example; minimatch 11.0.10, semver 7.8.6 and vite 8.4.4 in the web UI. Vite 8.4.4 closes GHSA-p4f5-76q4-ffq7, a critical flaw of the Vite development server; the built web UI that Krönika serves does not run that server.
- The DR lab Postgres image starts from a base pinned by its digest.
- The `tumult` and `tumultd` images take the Debian security updates of their build day (`apt-get upgrade`). The trivy scan of the release found fixed flaws of high and critical severity in the Debian packages of both bases, and stopped the first build of the tag before any image was published.
- A link in the evidence of a manual record takes only an http or https address (XSS-01 of the Shannon pentest, high). An Operator could store a `javascript:` address as a `url` link, and a click on it in Krönika ran a script as the person who clicked. `POST /api/manual/experiments/{id}/attachments` now refuses a `url` that is not an absolute http or https address, and a `ticket` that has any other scheme, with 422 and the reason. It refuses an address with a control character or a space at either end too. A ticket key such as `OPS-7` is still taken. `tumult manual attach --link` goes through the same check.
- Krönika shows a stored link as a link only when its address is http or https. Any other address shows as plain text, through one shared helper. This guard also covers the links stored before this release: a `javascript:` or `data:` link already in a lake shows as text and cannot run, with no change to the lake. A ticket key now shows as text too; before, it was a link to a page that does not exist.
- An AI pentester, Shannon, attacked the running Krönika of the demo stack. The [Pentest](docs/security-assessment.md#pentest) section of the security assessment lists its 18 findings, how we rated each, and what we did. The API reference no longer says that the first change of a one-time password ends the tokens of the user; it keeps them.
- SECURITY.md says how each change is checked and supports the latest 3.1.x. The [security assessment](docs/security-assessment.md) is checked again for 3.1.1, and lists the lab images as not scanned.

### Removed

- The Rust control panel of the demo (`demo/control-panel`, `docker/Dockerfile.demo-control-panel` and the service `demo-control-panel` on 8087). The tour takes its place.

### Upgrade notes

- The lake moves from v33 to v34. Back up the lake, replace the binaries and restart `tumultd`: the first open copies the lake to `lake.duckdb.v33-to-v34.bak`, then upgrades it. A 3.1.0 build refuses a v34 lake.
- `make demo` needs Docker with Compose v2 and the Buildx plugin. Give Docker 11.4 GB of memory, or 7.4 GB with `SIGNOZ=0`.
- `make demo` adds a random `TUMULT_MCP_TOKEN` to an `.env` that has none. A client of the demo tumult-mcp that sent `tumult-demo` reads the token from `.env` now.
- The control panel on 8087 is gone. Open the labs shell on <http://localhost:8088/> and take the tour.

## [3.1.0] - 2026-12-14

This release makes the Star Map show real things: what a host, a service
and a database are, every entity of entity events, and a topology loaded
while the daemon runs. GameDays get a plan of their day, a score with a
medal and a team leaderboard, also for a GameDay that `tumult gameday run`
ran. `make demo` starts the demo, SigNoz and Krönika as one stack with
one command. The lake stays at v33. Read the
[3.1.0 release notes](docs/releases/3.1.0.md). The parts of the learn
labs are here. The new learn labs, for DR, performance and resilience,
come in 3.1.1.

### Added

- `POST /api/topology` loads a topology file while the daemon runs. `tumult topology import` writes the lake file itself, so it needs the daemon stopped. An admin with no environment scopes now sends the same TOML to the daemon, which checks it as the command does and replaces the whole declared topology. The next Star Map shows the services and their `depends_on` edges. A file with an error is `400` with the reason, and nothing changes.
- The demo of the web UI declares its topology. `demo/kronika/topology.toml` names every system a demo experiment tests, of the web UI demo and of `make demo`, as a service with its dependencies, and the seed sends it to the daemon. The Star Map of the demo showed the tested systems with no dependency between them. `make demo-check` asks the map for every service and dependency of the file.
- The Star Map says what a host, a service and a database are. The drawer of a host lists its id, name, IP and MAC addresses, architecture, operating system and cloud. The drawer of a service lists its versions, the hosts and pod addresses its spans name, and where it was reached. The drawer of an external peer lists the address and port its callers reached, the network peer, the transport and protocol, the database (`db.namespace`) and its instance (`db.instance.id`, or the attribute of its database). `GET /api/starmap` gives them as the `details` of a node: `{key, values, more}`, at most ten values each. They follow the environment scope of the user, and nothing checks them: they are what the senders said. See [Star Map data](docs/guides/star-map-telemetry.md#what-a-host-a-service-and-a-peer-say-about-themselves).
- Star Map: every entity that entity events report is on the map, not only hosts and deployments. A `k8s.node` is a host. A stateful set, daemon set, replica set, job or cron job is the workload `wl:<namespace>/<kind>/<name>`. A pod, a container, a namespace and an entity of any other type is a node of its own on the ring of workloads, `obj:<entity key>`. A pod hangs from the workload that owns it and runs on its node, and a container hangs from its pod. Each has its `liveness`, and the drawer lists its entity type, namespace, node, phase and image. See [Star Map data](docs/guides/star-map-telemetry.md#deployments-and-hosts-from-entity-events).
- A host that the Collector reports is described by its resource. `host_metrics` sends the `host` entity with no description, so the host had no name on the Star Map. When the daemon takes the `host.id` of a host from the resource, it now also stores the `host.*`, `os.*` and `cloud.*` attributes of that resource in the description, under the rules of every description key. Turn on `host.ip`, `host.mac` and `os.version` in `resourcedetection` to see them. See [Entity events](docs/guides/entity-events.md#describe-a-host).
- GameDays have a plan of their day: an optional `plan` section with `starts_at`, `duration_min`, `location`, `aim` (the medal to aim for), `teams`, `roles` and `agenda`. It changes nothing of a run or the score. `tumult gameday run` and `POST /api/gamedays/validate` refuse a plan that does not hold, and say why. `GET /api/gamedays/{id}` returns it, and the board gives the start and the aim of each GameDay.
- Krönika: **Plan a GameDay** replaces the box of TOON on the GameDays list. It takes the operator through five steps: the day and its goal, the experiments to play in order, the targets, the medals and achievements to win, and the frame of the day. A **Run sheet for the day** says what to do before, on and after the day. The page of a GameDay with a plan opens on **The day**, and the list says when the next day is. The TOON box stays as **Paste TOON instead**.
- Krönika: GameDays keep score. The page of a GameDay shows a **Scoreboard** with the score of the latest campaign, its medal, how far the next medal is, the change since the campaign before and a best-yet mark; then its **Achievements** and the **Campaign history**. The GameDays list shows the latest and best score of each GameDay and a **Team leaderboard**.
- GameDay scores in the daemon. `GET /api/gamedays/{id}/scoreboard` lists the campaigns of a GameDay, newest first. A finished campaign has the score of `tumult gameday run` against the bar of 0.90, a medal (`gold` from 0.90, `silver` from 0.75, `bronze` from 0.50), its change since the campaign before, whether it is the best one, and the achievements it earned, such as **Clean sweep** and **Personal best**. `GET /api/gamedays/board` lists every GameDay with its latest and best score, and ranks the teams of the org file by the points of their experiments: 1 for a step that came to a verdict, 2 more when it passed, 1 more when it recovered within its target. The scores are computed from the runs of each campaign, so a campaign that ran before this change has one too. Both follow the environment scope of the user. The daemon does not run the shared load of a GameDay: for a campaign of the daemon the load is `not measured` (`load_impact_tolerance` is `null`), and the parts that were measured share its weight. A GameDay with no load keeps the four weights.
- A GameDay campaign that stopped scores the share of its plan that it reached. A campaign that was aborted, or that ran fewer steps than its plan, scores the score of its steps times the steps that ran over the steps of the plan, and its medal comes from that score: two of three steps that each pass in time score 0.67, bronze. The reason shows beside the score and the medal, such as `stopped after 2 of 3 steps`, in `GET /api/gamedays/{id}/scoreboard` (`stopped` and `reached`), on the board, on the GameDays list and on the **Scoreboard**. The change, the best campaign and the achievements use the same score, and **First GameDay** and **Regular** count a campaign that ran at least half of its steps. On the **Team leaderboard** the pass points of each team in such a campaign are times the same share, rounded down.
- `tumult gameday run` stores the GameDay itself after its runs: through the daemon (`POST /api/import/gameday`) when `TUMULT_DAEMON_URL` is set, with an operator token in `TUMULT_DAEMON_TOKEN`, else in the lake. Krönika shows it on the GameDays page as a campaign with its score and medal, and its steps score on the team leaderboard. A GameDay whose files Krönika holds already joins that GameDay; the same journal is stored once. Its score keeps the load part that its shared load measured. The scoreboard (`source`) and the board (`sources`) say where each campaign ran, `cli` or `daemon`, and the GameDays list and the campaign history have a **Source** column.
- One command for the demo and Krönika. `make demo` starts one Docker stack, the compose project `tumult-demo`: the demo system, SigNoz and Krönika with demo data, on one network. It writes the three `KRONIKA_*` values to `.env` when they are missing and keeps the ones that are set, makes the token of tumult-mcp, runs one fault per domain so that the dashboards and Krönika have data, and ends with the addresses of Krönika, the control panel, SigNoz, the demo app and the MCP server, the password of `admin` and where that password is. `make demo-stop` stops the stack and keeps its data. `make demo-reset` deletes all its data and starts again: the way back in when the password of `admin` is lost. `make demo-down` stops the stack and deletes its data. `make ui`, `make ui-down` and `make ui-reset` are other names of `make demo`, `make demo-stop` and `make demo-reset`. When a container of another project holds port 14318, Krönika takes ports 24318 and 24317 and says so.
- The demo stack sends what it does to Krönika. The demo collector sends its traces to SigNoz and to Krönika, and the host it runs on to Krönika. `tumult run` in the demo MCP container sends each journal to Krönika, with an operator token of its own user, `demo-mcp`.
- `SIGNOZ=0 make demo` leaves SigNoz out of the stack, about 4 GB less. `.env` keeps `SIGNOZ` and `COMPOSE_PROFILES`, so the next starts and `make demo-check` do the same until `SIGNOZ=1 make demo`.
- Every service of the demo stack has a memory and a CPU limit. The limits add up to 9.4 GB with SigNoz and 5.4 GB without, and 2 GB more with the profile `forecast`. `make demo` warns when Docker has less memory than that. The table is in `demo/CONTRACT.md`.
- `install.sh` builds and starts the same demo stack as its last step, and ends with the address of Krönika and the password of `admin`. `TUMULT_SKIP_DEMO=1` skips it, and `TUMULT_SKIP_UI=1` works too. If the stack does not start, the install of the CLI stays and the script names `make demo`. The README says what the install starts: each service, what it is for, its address and its memory limit.
- `make demo-check` checks the demo stack itself. It deletes all the data of the stack first, and its first line says so. Then it builds and starts the stack, and every run of the check lands in the Krönika of the stack, which the check asks for the DR view, the DR page and reports, the DORA exports, the demo incident and the Star Map. It leaves the stack up. `scripts/demo-check.sh --starmap-only` only reads, and needs no Docker.
- The demo of the web UI has SLOs. Its seed sends 14 days of made-up requests of the service `api-worker`, with one bad day, and defines three SLOs on them: one met, one with its error budget nearly spent, and one draft that misses its target, for the approver `bob` to review. The **SLOs** page was empty in the demo.
- Parts of the coming learn labs. A shared lab kit in `labs/kit` holds the local access guard, the browser sessions, the run lifecycle and its routes, the tutor hook, the page shell and test helpers. A lesson manifest lists the lessons of a lab as data in one JSON file: the experiment, the values a learner may set with their ranges, the steps of a run and checks on facts of the run journal. A broken file stops the lab, and the message names each broken field. The format is in `labs/kit/README.md`.
- DR lab targets in `dr-lab/targets/`: a Postgres 16 pair whose control program stops, kills, starts and copies a server, and pauses or resumes its replication, through an HTTP API on the internal lab network with a control token, never through the Docker socket. An orders app writes a numbered order every 200 ms to the server that takes writes, follows a promoted standby without a restart, and counts the confirmed orders a server lost.
- Performance lab: the downstream mode of the shop. With `SHOP_DOWNSTREAM_URL` set, each checkout also calls that service once while it holds its worker, so a slow downstream fills the workers. Shop build 1.4.0 waits only `SHOP_DOWNSTREAM_TIMEOUT_MS` (300 ms by default) and answers with the status `fallback`. With no URL set the shop answers as before. See `perf-lab/README.md`.

### Changed

- The chaos lab runs on the lab kit, and its four lessons and their experiment are data (`chaos-lab/agent/lessons.json`). It looks and works as before. Its image takes the kit from a second, named build context: keep `labs/kit` next to `chaos-lab/` when you copy the lab. The start scripts say when Docker BuildKit (the buildx plugin) is missing, and the crash test reads `LAB_URL` like the browser test.
- The demo collector publishes no OTLP port any more: Krönika has 14317 and 14318, SigNoz 3301, and the collector keeps 18888 for its own metrics.
- `make demo-check` no longer starts a second Krönika, the compose project `tumult-demo-check-kronika`. `docker/docker-compose.demo-check.yml` and the make targets `demo-base` and `demo-env` are gone.
- A GameDay campaign that names no environment, as one of `tumult gameday run`, shows only to a user with no environment scope. It counted as `dev` before.

### Fixed

- `install.sh` runs a second time from the same folder. It stopped with `fatal: destination path 'tumult' already exists`. It now updates the clone with `git pull --ff-only` and installs it; a clone that cannot update is installed as it is, with a warning. A folder named `tumult` that is no clone is left alone, and the script says so.
- `install.sh` leaves a `tumult` command that works. Without write access to `/usr/local/bin` it only printed a warning above the build output, and `tumult` was not found. It now copies `tumult` and `tumult-net-proxyd` to the first folder that is on the `PATH` and writable: `/usr/local/bin`, `~/.local/bin`, `~/.cargo/bin`, `~/bin` or `/opt/homebrew/bin`. If there is none it copies to `~/.local/bin` and ends with the `export PATH` lines to run. It also says when another `tumult` comes first on the `PATH`. `TUMULT_INSTALL_DIR` chooses the folder.
- Colours meet WCAG 2.2 AA in the places a scan of every page of the web UI, in both themes, found under it. The Stop run button no longer sets red text on a red tint (4.0:1 in the light theme). A hidden kind or relation of the Star Map and a suppressed finding in its drawer are no longer faded with opacity (2.2:1 to 3.7:1); they take a quieter text colour, and a hidden chip has a dashed edge and stays struck through. The heading of an error on the Performance page is in the text colour. The button that removes a link of an incident is 24 px each way. Two new checks keep it so: no text in a status colour on a tint beside a badge, and no opacity on anything but a control that is off
- `tumult tui` reads on a light terminal and on any palette. A new row had a fixed dark green background, on which dark text could not be read; it is now bold and has a `+` in its last column. Secondary text was bright black, which some palettes draw in the colour of the background; it is now the text colour of the terminal, dimmed
- `install.sh` says what each line is without colour: `✓`, `warning:` and `error:`. The four kinds of line differed only in the colour of `[tumult]`. It writes no colour when `NO_COLOR` is set or when its output is not a terminal
- The muted text of the demo control panel is 4.5:1 or more on its sidebar (it was 4.4:1)

### Security

- `tumult_analyze_store` of the MCP server no longer reads the secrets of the lake. Its SQL ran on the whole lake, so a token of any role, a viewer too, could read the password hashes of `users`, the hashes of `sessions` and `tokens`, and the signing keys and addresses of `webhooks`: by name, through a CTE, a subquery, a view, `query_table`, `query`, `SUMMARIZE` or `PIVOT`, and through the error of a cast. Tumult now asks DuckDB for the plan of each query before it runs, and refuses the query when the plan reads a table that is not evidence, the catalog or a file. It refuses `PIVOT` too, since DuckDB reads its table while it parses the query. It also takes only one statement, and refuses table functions that choose their table as the query is prepared (`query`, `query_table`, `histogram_values`); only `range`, `generate_series` and `unnest` are allowed. Every table of the lake is on the list of evidence or the list of private tables, and a new table stays private until it is listed. `tumult_analyze` follows the same rule. See the [MCP guide](docs/guides/mcp-guide.md#safety).
- `POST /api/ask` checks the plan of each query the same way, behind its guard. The guard already refused these tables, so this is a second wall.
- `POST /api/ask` gives at most 500 rows for every question. A `LIMIT` in the SQL, such as one in a subquery or one above 500, turned the cap off, so a question could return every row of a table. The query now runs under an outer `LIMIT 500`, and the `sql` of the answer shows it.
- `make demo` and the installer keep the `.env` of the demo stack, which holds the password of `admin` and the tokens, readable by its owner only (mode 0600). Before, a fresh clone ended with the file at mode 0644.
- tumult-mcp of the demo sends its runs to Krönika with an operator token of its own user, `demo-mcp`, not with the bootstrap token of `admin`. `make demo` asks Krönika for the token, writes it to `.env` as `TUMULT_MCP_DAEMON_TOKEN`, and asks again when Krönika no longer knows it.
- The demo stack publishes its ports on 127.0.0.1 only. In 3.0.10 the demo published every port on every address of the machine, among them the database (5433), SSH (2222), the MCP server (3100) and the OTLP ports of its collector.

### Upgrade notes

- The lake stays at v33. Replace the binaries and restart `tumultd`.
- `make demo` is the one command of the demo and of Krönika.
- A Krönika of 3.0.10 or earlier runs as the compose project `tumult-kronika`, with the ports and container names of the new stack. `make demo` stops it and keeps its data. The new stack keeps its data in the volumes of the project `tumult-demo`, so Krönika starts with new demo data. The old data stays in `tumult-kronika_tumult-kronika-data`, and `make demo` prints the `docker volume rm` line that deletes it.
- Give Docker 9.4 GB of memory for the demo stack, or 5.4 GB with `SIGNOZ=0 make demo`. SigNoz is on by default.
- The demo collector publishes no OTLP port. Send OTLP to Krönika on 127.0.0.1:14317 (gRPC) or 14318 (HTTP). Traces sent there are in Krönika, not in SigNoz. Its ports 18889 and 13133 are gone.
- An image `tumult-demo-check-kronika:latest` that an earlier `make demo-check` built stays as a build cache. Delete it with `docker image rm tumult-demo-check-kronika:latest`.
- `tumult gameday run` now stores the GameDay as a campaign after its runs: in Krönika when `TUMULT_DAEMON_URL` is set, with an operator token in `TUMULT_DAEMON_TOKEN`, else in the lake.

## [3.0.10] - 2026-12-08

This release brings DORA data exchange: Tumult reads and writes the files
that a financial entity, its authority and its auditor already use. The
register of information goes out as template B_06.01 and comes in as an
EBA report package. Major incidents come in from the reports sent to the
authority. The DORA catalogue and the DORA view go out as JSON and OSCAL.
A change of a service asks for a re-test. And SLOs: define one, follow its
error budget, and read a run against it. The lake moves from v28 to v33.
Read the [3.0.10 release notes](docs/releases/3.0.10.md). The learn labs
are not in this release: they come in 3.0.11.

### Added

- Register of information, out: template B_06.01 of the function register as the CSV file of an EBA report package, with the DPM columns `c0010` to `c0100` and the EBA codes of data point model 4.0, one row per active function. Get it from `GET /api/dora/export/roi?lei=` (the same file as `GET /api/roi/b_06.01.csv`), `tumult roi export` (the same as `tumult dora export roi`) or **Download B_06.01** on the DORA view. RTO and RPO go in whole hours, rounded up. A function never assessed is written as `9999-12-31`. An export the authority would reject is refused and lists every fault to fix: the API answers 409 with `faults`, the CLI exits `1`. (R7a, R7b)
- `org.yaml` takes `roi_code` on a function: its code in your RoI tool, `F` and a number, such as `F1`. The DORA view shows it in an **RoI code** column. (R7a, FX3)
- Register of information, in: `tumult roi import <PATH>` and `POST /api/roi/imports` (Operator) read the package as a zip, the folder it unpacks to, or one table file. Tumult reads B_06.01, B_05.01, B_02.02 and B_07.01 by the DPM codes of their header. `GET /api/roi/imports` lists the imports, and `tumult roi remove` or `DELETE /api/roi/imports/{id}` removes a wrong one with its rows. The register in force is the import that holds B_05.01, then the one of the latest reference date, then the one sent last. (R9a, FX3)
- Reconciliation: two new sections of the org file, `providers` and `own_peers`, bind the external peers of the Star Map to the providers of B_05.01. Each peer is covered by a provider, is your own, or is not in the register. A peer that a function reaches and that the register does not cover is the new risk `peer_not_in_register`. Read it with `GET /api/roi/reconciliation?lei=` or `tumult roi reconcile`. (R9b)
- Incident import: `POST /api/incidents/import` and `tumult incident import <file> --format tumult|fi-se-v2|cssf-dictir-v1` read the file format `tumult.incidents/v1`, a report to Finansinspektionen (Sweden, DORA schemas v2) or a DICTIR report to the CSSF (Luxembourg). The answer says `created`, `updated` or `duplicate` per incident. A file is 4 MiB at most. The JSON Schema is `docs/schemas/tumult.incidents.v1.schema.json`. (I1, I2, I3)
- Incidents: `GET /api/incidents`, `GET /api/incidents/{lei}/{ref}`, `tumult incident list` and `tumult incident show`. `tumult incident link` and `unlink`, the links routes and the incident page add and remove a link to a function, service, workload or test. An operator reads the text of the reports; a viewer reads the ids, stages, dates and links. (I3, I5, FX4)
- Krönika: an **Incidents** page in the side bar. It lists the incidents of a legal entity with their stage, dates, loop (`closed`, `open` or `not scored`), late reports and links. The page of one incident says why its loop is closed or open and shows each report as it was sent. The demo imports one made-up incident, `DEMO-INC-1`. (I5)
- DORA score: imported incidents score the rows of Art. 11(8), 13(3), 18(1) and 19(4)(a) to (c), and pillar L. An incident closes when every test linked to it passes after the incident was over. A late report is said in words, such as `intermediate report sent 21 h 30 min after its deadline`; lateness never lowers the value. (I4, FX4)
- Files for auditors: `GET /api/dora/export/catalog` (the requirement registry as Tumult JSON, schema `docs/schemas/dora-catalogue-1.schema.json`), `GET /api/dora/export/oscal` (an OSCAL 1.2.1 catalog, or with `profile=core` or `profile=full` a profile) and `GET /api/dora/export/results` (the DORA view of one legal entity as OSCAL assessment results: observations and risks, no findings and no verdict). `tumult dora export catalog|oscal|results|roi` writes the same files, and the DORA view links them. Each row links its article on EUR-Lex and its paragraph in the Official Journal. The files of each registry version are in `docs/downloads/dora/`. No export names a person. (O1, O2, O3, O4, FX6)
- Re-test after a change: record a change of a service with `POST /api/changes` (Operator) or `tumult change record --service payments-api --service-version 1.5.0 --env prod --source ci`, and list them with `GET /api/changes` or `tumult change list`. (C19a)
- DORA rows `dora.art11.6.a.change` (DORA Art. 11(6)(a)) and `rts1774.art17.2` (RTS 2024/1774 Art. 17(2)) ask for a test after a substantive change of a service of a critical or important function: a new major or minor version, any change of other version text, or a change recorded as substantive. A re-test is due 30 days later. `score.retest` in the org file sets the version part, the settle time, the debounce and the grace days. (C19b, FX5)
- An open re-test shows as the risk `retest_after_change`, on the DR page under the day the next test is due (`GET /api/dr` gives `retest` and `cause`), and in the gate. Autopilot reads the recorded changes too. (C19c, C19d)
- Gate: `GET /api/gate/{target}` names the functions behind the target (`functions`), the status of their DORA rows (`dora`) and the open re-tests (`retest`). `retest=off|warn|fail` says what an open re-test does, and `version=` asks whether a new version would ask for one. `tumult gate` takes `--retest`, `--service-version` and `--format text|json|markdown`. (C19c, FX5)
- CI templates: `deploy/ci/github-gate.yml` and `deploy/ci/gitlab-gate.yml` have a job `record-change` that records each deploy, with an operator token in `TUMULT_CHANGE_TOKEN`. (C19d)
- SLOs: an SLO file names a service, an SLI (`availability` or `latency`, from spans or a request histogram), a target, a rolling window of 1 to 90 days, a criticality and burn-rate alerts. Every rule is checked when the file is read. (S2)
- Krönika: an **SLOs** page in the side bar, the page of one SLO (attainment, error budget left, burn rate, the events of each day, alerts and versions) and **New SLO**, a guided flow in five steps. **Edit** saves a new draft, and a retired SLO can come back as a draft. A save is a draft; an approver activates it. (S8, FX2)
- `GET /api/slos`, `GET /api/slos/{id}` and `POST /api/slo/check` (Viewer), `POST /api/slos` (Operator), and `POST /api/slos/{id}/activate` and `/retire` (Approver). (S8)
- Proposed SLIs: `GET /api/slo/suggest` and `tumult slo suggest` propose an availability SLI and a latency SLI for the busiest operations of each service, with a target the service meets today. (S4)
- The daemon counts the good and the valid events of each SLO in use per UTC day, and counts each day of the window again every hour, so late telemetry is counted. (S5, FX2)
- An SLO in a run: an objective names it with `slo: <id>`, and `tumult run --slo <file>`, `tumult gameday run --slo <file>` and the MCP `slo_paths` give it. A daemon run reads the SLOs the lake keeps in use. The journal (`slo_impacts`), the run summary, the HTML report and the run page say what the run cost each SLO, and read an outage against RTS 2024/1772. (S7, FX1)
- `tumult slo check <slo.yaml> --journal <journal>` judges an SLO on one run, with no daemon. `tumult slo export --openslo` and `tumult slo import --openslo` write and read OpenSLO v1. (S5, FX2)
- DORA: active SLOs connect the SLO feed. Rows `dora.art10.2` and `dora.art17.3.a` count a function served by an active SLO with a burn-rate alert, and pillar S reads the SLOs over their windows. (S6)
- Star Map: each SLO in use is an `slo` node that `measures` its service. (S8)
- DORA row `rts1774.art9` (RTS 2024/1774 Art. 9, capacity and performance management) counts load runs that ran their whole plan with a judged latency, throughput or capacity objective. (P6)
- `tumult gameday run --no-ingest` stores none of the runs. (R5)
- MCP: beside a process that holds the lake, `tumult_run_experiment` sends the journal to `TUMULT_DAEMON_URL` when it is set. (K1)
- Guides: [SLIs and SLOs](docs/guides/slis-and-slos.md), [Exports for auditors and authorities](docs/guides/dora-exports.md), [Re-test after a change](docs/guides/retest-after-change.md) and [How a run starts](docs/guides/how-a-run-starts.md), with new diagrams of each way to run. (S1, O4, C19d, L1)

### Changed

- Lake schema v33, from v28: step 29 keeps SLOs, step 30 incidents, step 31 service changes, step 32 imports of the register of information and step 33 whether an incident report gives the time it was sent. A lake of 3.0.9 upgrades on its first open, after a copy named `lake.duckdb.v28-to-v33.bak`. A 3.0.9 build refuses a v33 lake.
- The requirement registry is `2026.12.5`, from `2026.12.1`. It adds `rts1774.art9`, `dora.art11.6.a.change` and `rts1774.art17.2`, and scores the incident rows, the SLO rows and `dora.art28.3` from imported data. A full-framework entity has more applicable rows, so its coverage and unknown share can move. Stored days keep their registry version.
- Gate: an open re-test after a change makes the verdict `warn` by default. A pipeline that runs `tumult gate --fail-on warn` fails on it; pass `--retest off` to keep the old verdict. The shipped CI templates pass `--retest fail`, so they fail while a change waits for its re-test; set `TUMULT_GATE_RETEST` to `warn` or `off` to keep a pipeline passing. (C19c, C19d)
- `tumult gameday run` stores each run of the GameDay as `tumult run` does: in the local lake, or through the daemon when `TUMULT_DAEMON_URL` is set. Beside a daemon that holds the lake, it stops before its first step unless `TUMULT_DAEMON_URL` or `--no-ingest` is set. (R5)
- MCP: `tumult_run_experiment` checks the lake before its first step. Beside a running `tumultd` with no `TUMULT_DAEMON_URL`, the run is refused before any step; before, the fault ran and then the store failed. (K1)
- A GameDay of the CLI or MCP that stops before its last experiment fails, whatever its score, and says where and why it stopped. (FX1)
- `tumult org check` and `POST /api/org` check the fields of a function that fill B_06.01: the licensed activity, `impact`, `reasons` (300 characters at most), a name and activity taken once per legal entity, and `roi_code`. Some cases are warnings only. The daemon still reads a stored file that fails a check. (R7a)
- The side bar has **Incidents** and **SLOs** after Disaster recovery. Each entry is 4 px shorter, so all show at 1440 x 900. (I5, S8)

### Fixed

- A metric point keeps the `service.name` of its resource. Points stored before name no service. (S4)

### Security

- The new `zip` dependency (MIT), used to read register packages, is version 9, clear of RUSTSEC-2026-0367, RUSTSEC-2026-0368 and RUSTSEC-2026-0369. It reads stored and deflated entries only. (R9a)
- serde_json 1.0.157, for RUSTSEC-2026-0649. pin-project-lite 0.2.19, since 0.2.17 was yanked.
- A register import refuses a file it cannot read safely and keeps nothing of it: over 64 MiB, over 64 entries, over 512 MiB unpacked, a path outside the package or a symbolic link. It keeps no personal data: a provider that is a person keeps no name, the codes of a person are kept as a SHA-256 hash, and email addresses are removed. (R9a)
- An incident import drops the contact persons and the indicators of compromise. (I1, I2)
- While sign-in is on, the person who saved an SLO draft may not activate it. (S8, FX2)

### Upgrade notes

- Back up the lake, replace the binaries and restart `tumultd`. The first open upgrades the lake from v28 to v33 and keeps a copy, `lake.duckdb.v28-to-v33.bak`. To go back to 3.0.9, stop Tumult, copy the `.bak` file to a new name, point `TUMULT_LAKE_PATH` at it and start 3.0.9; what was stored after the upgrade is not in the copy. Read [the lake and its upgrades](docs/operate/lake.md).
- The registry `2026.12.5` adds rows, so DORA coverage and the unknown share can move on the first day scored after the upgrade.
- Gate and CI: see the re-test lines under Changed. Pass `--retest off`, or set `TUMULT_GATE_RETEST`, to keep the old verdicts.
- Scripts that run `tumult gameday run`, or an MCP client that runs experiments, beside a running `tumultd`: set `TUMULT_DAEMON_URL` (and a token), or the run stops before its first step.

## [3.0.9] - 2026-12-07

This release comes from a functional review of the whole product, page by
page and command by command, and the fixes it asked for. DORA gets one
catalogue with one id per row, the twelve test types of Art. 25(1), a year
view and the testing year report R6. Every way to run an experiment makes
the check of `tumult validate` before the first step. The tools give
evidence numbers in place of verdict words. There is no schema change: the
lake stays at v28, so 3.0.7, 3.0.8 and 3.0.9 open the same lake. Read the
[3.0.9 release notes](docs/releases/3.0.9.md).

### Added

- DORA: the twelve test types of Art. 25(1) on the DORA view, in `GET /api/dora` (`test_types`, for the legal entity and per function) and in the R2 evidence pack. Each type has its runs and records of the last 365 days and its source: runs, records, both or none. Chaos and DR runs, and failover, drill, restore, backup, GameDay and tabletop records, are scenario-based tests; performance and robustness runs are performance testing; security runs are vulnerability scans; pentest and TLPT records are penetration testing. The other seven types are left to other tools. It is a view, not a score: row `dora.art25.1` still counts disciplines. (D3)
- DORA: a year view. `GET /api/dora` and `GET /api/maturity` take `year`, as `year=2025`, and count only the runs and records of that calendar year, 1 January to 31 December in UTC. The answer names the year in a `year` block. A year that has not started, a year before 1970 or a value that is not four digits is a 400. (D4)
- The testing year report (R6): one critical or important function in one calendar year, for the management body (DORA Art. 13(5)). Tests by kind, each test with its id, the registry rows with no evidence of the year, the findings and their re-tests. Numbers and ids only. Make it with `POST /api/reports/v2/generate` (`{"type": "testing-year", "function": "cif-0001", "year": 2025}`) or `tumultd report --template testing-year --function cif-0001 --year 2025 --out year.pdf`. The report list shows it as R6. (D4)
- The DORA heatmap shows org units on request, with a **Functions** and **Org units** switch; the URL keeps it as `by=org`. (C2)
- Star Map: hosts from entity events, when `KRONIKA_ENTITY_EVENTS` is on: a node of the kind `host`, `host:<host.id>`, with its `liveness`, and a `runs_on` edge from each service whose spans name the same `host.id`. The link is never guessed from a name. `kinds=host` keeps only hosts.
- Star Map: a **Refresh** button with the time the map was loaded, and a reload every 30 seconds while the page is visible.
- Traces, Logs and the API take the ranges `15m`, `1h` and `6h`, and `interval` takes `15s` and `1m`. A trace opened from Traces or Logs keeps its range. `tumult topology suggest --range` takes the short ranges too. (T1)
- MCP over HTTP: `TUMULT_MCP_ALLOWED_ORIGINS` names more origins a browser page may call the server from. (A1)
- `tumult recommend` reads the store: one item for each untested script plugin, each experiment whose last judged run deviated, failed or halted, and each experiment not run in 30 days, with a draft experiment in TOON. `--no-draft` leaves the drafts out. `tumult_recommend` (MCP) shares it, with the new fields `kind`, `subject`, `next_step` and `draft_toon`. (A3)
- The CLI and the MCP server export telemetry to an `https://` OTLP endpoint, trusting the system store or `OTEL_EXPORTER_OTLP_CERTIFICATE`. The CLI trusts a daemon with a private CA through `TUMULT_DAEMON_CA_FILE`. (A2)
- tumult-net: the probes `reachable` and `measured_latency` can be called from a step. Native plugins say which of their functions are probes. (B6)
- Docs: pages for tumult-net, tumult-cloud and tumult-timewarp under Plugins. (B6)
- `make wipe` stops the lab and deletes its volumes. (C6)
- `GET /api/webhooks` gives the run event names as `known_events`, and the Webhooks page shows them under the form. (A3F)
- `tumult run` says on stderr when it starts to watch for recovery and for how long at most, and the summary says when the steady state did not come back in the time it watched. (U1)
- `tumult gameday analyze` takes the `.gameday.journal.toon` file as well as the `.gameday.toon` file. (U1)
- Each objective cell of `GET /api/posture` has `recovered`: true, false, or left out when the verdict measured no recovery. (P23)
- Docs: a new HTTP API reference page (`docs/reference/http-api.md`) lists every route of the daemon with the role it needs and the body of each write. `scripts/check-docs.py` checks it against the route table, and checks that every `KRONIKA_*` and `TUMULTD_*` setting and `tumultd_*` metric the code reads is named. (C5)

### Changed

- DORA requirement ids have one form, written from the cite of the row. Five rows have a new id: `dora.art10.1` (was `dora.art10.1.spof`), `dora.art11.6.a` and `dora.art11.6.b` (were `dora.art11.6a` and `dora.art11.6b`), `dora.art11.6.sub2` (was `dora.art11.6.switchover`) and `dora.art12.3.sub2` (was `dora.art12.3.ccp`). The old ids still name the same row in stored records, days, journals, GameDays and org files; nothing stored is rewritten. The registry version is `2026.12.1`. (D1)
- The hint for an unknown DORA id names the id the reference is read as, never another row. `GET /api/dora/{article}` takes every article form. The Star Map has a compliance node for every article of the requirement table. (D1)
- `tumult compliance` and the MCP tool `tumult_compliance` give numbers, not a verdict: the line `Evidence verdict: COMPLIANT`, `PARTIAL` or `NON-COMPLIANT` is gone. (D2)
- GameDays show their score against 0.90 in place of a verdict word, such as `Status:  3/4 PASS (score 0.86 is below 0.90)`. Exit codes keep their meaning. A new GameDay journal no longer writes `compliance_status`; an older one still reads. The demo control panel shows no verdict badge. (D2)
- DORA score: a status of `none` while evidence is held reads `insufficient` in `status_text` and `actual_text`, R2, the DORA view and the level 3 gate. The value `none` stays in `status` and `actual`. Art. 25(1) counts disciplines: a DR run or exercise counts as robustness. (B16)
- Every way to run an experiment makes the check of `tumult validate` before the first step: `tumult run` and `--dry-run`, `tumult gameday run`, the MCP tools `tumult_validate`, `tumult_run_experiment` and `tumult_gameday_run`, autopilot playbooks, and the run queue of the daemon (runs, schedules and GameDay campaigns). The check covers script files and argument names, DORA ids and plan scenarios, placeholders and plugins. A GameDay with one bad experiment runs nothing. A queued or scheduled run that fails the check is `failed` with the error and an `execution_failed` audit row. (B2, B2b)
- `tumult run` refuses a DORA id or plan scenario the registry does not know. The dry-run plan lists the controls. (B2)
- `tumult gameday run`, `POST /api/gamedays/validate`, `tumult org check` and `POST /api/org` refuse an unknown DORA id. The daemon still reads a stored org file with one. (D1)
- Scores: one compliance score, the mean of experiments weighted by criticality, for a target, a unit and the company. The portfolio of `GET /api/scores` and R1 give the number of the Scores page. The gate score of a target weighs by criticality in `org.yaml`. R1 ends with the evidence disclaimer. (B14)
- Charts cut a range into the buckets of one table, 15 seconds for `15m` up to 1 day for `7d` and more. `/api/timeseries` and `/api/metrics/query` with no `interval` read daily buckets over `7d`, `14d` and `30d`. A bucketed read has at most 8640 buckets. (T1)
- API: each day of `experiments_per_day` in `GET /api/overview` has `pass`, `fail` and `no_evidence`, and its `v` is a whole number. (A4)
- API: a metric point that names no environment is shown only to a user without scopes. (B9)
- The run counters carry `resilience.target.environment` when the run names a target environment, and ingest keeps the resource `resilience.target.environment` on metric points and log records. (B9b)
- Webhooks: enabling a webhook checks its stored URL against the address rule. A stored webhook the rule refuses fails each delivery and reaches the dead letters. While the rule is on, deliveries use no proxy from `HTTPS_PROXY`, `HTTP_PROXY` or `ALL_PROXY`. (B11)
- MCP: a `store_path` is the configured lake or a store in the workspace. The `path` of `tumult_topology_import`, the `policy_path` of the autopilot tools and the `dir` of `tumult_autopilot_export` must be in the workspace. Input schemas mark only needed fields as required. `tumult_list_experiments` lists experiments only. `tumult_trend` prints the table of `tumult trend`. (B12, B12b)
- `GET /api/registry` leaves out GameDays; a run, dry run or schedule of a GameDay is a 422. Approvals, runs and dry runs carry `cannot_approve`, and the pages show its hint in place of **Approve**. (B18)
- `tumult analyze --query` prints each value as a person reads it, and takes a guard word inside a string, a quoted name or a comment. `tumult trend` fits 100 columns and counts runs with no objective. (B7)
- `tumult chaosgraph coverage-gaps` and `tumult topology recommend` read one fault catalog with native plugins, and pick a fault that fits each service. `tumult topology import` refuses an unknown key. (B5)
- `tumult discover` lists actions and probes apart, and native probes as probes. (B6)
- `tumultd import` stores a journal as `POST /api/import/journal` does, and prints `imported 1 run from the journal`. A journal imported without its definition keeps the target it records. (B13, C1)
- Autopilot: only a run that started counts for the daily budget, the cooldown and the autonomy ladder. `approve` and `deny` take a unique id prefix, find a decision however old, and refuse a decision that ran, was denied or was approved. (B4, B4b)
- Each binary installs one TLS crypto provider, aws-lc-rs. (B21)
- The bundled plugin scripts take every value as data and check its form before any tool runs. Pumba `random` and `restart` take `true` or `false` only. (B22)
- `make down` stops the lab and keeps its data. (C6)
- A load that measured no request says `no requests measured`. (C7)
- MCP: `tumult_compliance` gives the numbers of `tumult compliance` and no verdict. Its structured answer has `passed`, `failed`, `no_evidence`, `pass_rate`, `recovered_within_target`, `recoveries_measured`, `recoveries_unmeasured` and `recovery_compliance`. The `verdict` field is gone from the answer and the output schema. (F3)
- Evidence pack (R2): a pack follows its period. Its test register, independence count, attestation appendix and findings log list only the runs and records of the period, each experiment by its latest run in the period. A pack with no period still lists everything on record. (F2)
- The first admin made from `KRONIKA_BOOTSTRAP_ADMIN_PASSWORD` must change the password at the first sign in. An API token the account holds keeps working through that first change; a later password change still revokes the tokens. A restart with the setting still there keeps the password the admin chose. (A3F)
- `POST /api/webhooks` refuses an event name that no run event has, with a 422 that lists the known names. A stored webhook with an unknown name still lists, marked "(no such event)" on the page. (A3F)
- A journal of Tumult 3.0.3 or older no longer counts as a recovery of 0 s: a stored 0 reads as not measured, and the verdict on it as inconclusive, on every page, metric and report (R1 to R4). Means of the time to recover can change. The lake is not changed. (P23)
- `tumult` on a terminal prints one plain `error: <message>` line for a mistake, and no more than its summary for a run that deviated or was not stored, or a GameDay below its bar. Exit codes are the same. Off a terminal, stderr still ends with the `process.fatal` JSON line. (U1)
- `tumult run --journal-path` makes the folders of the path that are not there. A journal that is there still needs `--force`, and the error gives both command lines. (U1)
- `tumult recommend`: a draft sets only the arguments its script reads, leaves out a rollback its plugin does not list, and passes `tumult validate`. Native plugins are in its catalog, actions only, with no draft. The header is `=== Recommendations ===`, with a note that the items come from rules over the store. (F1)
- `tumult new`, the MCP `tumult_fault_catalog` and the authoring catalog name the arguments each script reads, from the script header. A scaffolded experiment sets no `target` argument that no script reads, and a rollback gets the arguments of its fault step. (F1b)
- Docs: the CLI reference, the experiment format (a section on guards and controls), ChaosGraph, the analytics and autopilot guides were checked against the binary, and `tumult-cli/tests/doc_pages.rs` keeps them so. (C4)
- Docs: the daemon settings name every setting, the Webhooks section gives the delivery body, the signature headers and the retries, and the reports pages cover R1, R3, the quick digests and who sees which report. (C5)

### Fixed

- `tumult run` exits `1` when the run was meant to be stored and was not, and names the journal. It no longer writes the local lake in place of a daemon it cannot trust over TLS. (B1)
- A Kubernetes step no longer panics with "Could not automatically determine the process-level CryptoProvider". (B21)
- Runner: the recovery watch covers the whole window, and a background step starts at its place in the method. (B3)
- MCP over HTTP: a client that sends no `Origin` header is served again, checked by its token. (A1)
- API: a scoped user sees the metric points and logs of their environments. (B9)
- Daemon: an unknown path under `/api`, `/v1` and the ops routes answers a JSON 404, a wrong method a JSON 405 with `Allow`, and every 4xx body is `{"error": ...}`. OTLP/HTTP with a body that is not protobuf answers 415. (B10)
- Overview: the deviation rate counts the runs of the pass rate; runs per day split by outcome; a change in seconds keeps its unit. (A4)
- A DR run that was aborted or interrupted leaves `/api/dr`, the DR page, R4 and `dr_tests`. (B15)
- A `file` secret loses one last line ending. Native plugins name a wrong argument type. `process-resources` finds its process by `pattern`. `dns-latency` fails with a message when the lookup gives no time. (B8)
- Reports page: R3 lists runs only, R5 the DR records of all time, R1 and R2 offer 30 days; digests are listed newest first; a missing metrics folder is a notice, not a 500. (B17)
- Resilience works at 390 px. Finding text rounds its numbers. A run that did not recover reads `at least N s, not recovered` in HTML, JUnit and R3. (B20)
- Sign-in: after the first password change, the page asks you to sign in again, and you return to the page you came from. (B19)
- Pages: a manual row opens its record, a refused call shows its reason alone, a date of another year shows its year, more filters live in the URL, and small slips. (C2)
- CLI: wrong flags and unknown filter values exit `2`; `tumult tui` without a terminal exits `2`; clearer messages for `init`, `new`, `store`, `validate`, `gate`, `perf` and `manual`. (C1)
- `tumult compliance` on a folder with no journal exits `1`. (D2)
- API: one rejection writes one audit event; validate names a fault of the definition; approve and reject refuse an unknown field; revoking an unknown token is a 404; a bad `TUMULTD_FORECAST_URL` stops the start; R4 refuses a target nothing names. (C3)
- Lab: the first experiment rolls back after a passing run, the failover example is not offered without the demo, `./start.sh all` works without the Agentic QE clone, one SigNoz dashboard import that can sign in. (C6)
- Three tests that failed at random on CI. (C7)
- The Logs page no longer fails with "500 Internal Error" after a daemon restart. Two log lines or two events of one run a few nanoseconds apart show as two rows. A GameDay that runs one experiment twice shows both steps. The Resilience page and the Star Map drawer no longer merge two rows whose texts read as one. (P1)
- The Star Map drawer says "observed at least 3, not recovered" for a run that did not recover. (P23)
- MCP: `tumult_compliance` over a folder with no journal it can read is a tool error. (F3)
- The CLI explains a daemon certificate marked as a CA (`CaUsedAsEndEntity`). (A3F)
- `tumult run` and `tumult gameday run` log the `recovery.window.shorter_than_rto` warning once per experiment. (U1)
- Docs: the five load and DR charts are PNG pictures that read in a dark view too. The landing page picture grids are even. (C8)

### Removed

- MCP over HTTP: the deprecated HTTP with SSE transport (`/sse` and `/messages`) and `--transport sse`. Use Streamable HTTP at `/mcp`. (A1)
- `tumult_core::compliance::compliance_verdict`. Nothing reads it now. (F3)
- The hand list of action arguments (`documented_args`) of the fault catalog: the arguments come from the scripts. (F1b)

### Security

- Webhooks: the address rule holds for host names. At each delivery the daemon resolves the name, checks every address and connects only to a checked one. `localhost` and `*.localhost` are refused at create, and redirects are not followed. (B11)

## [3.0.8] - 2026-12-03

This release grows the Star Map with ideas from a study of NVIDIA
auto-ontology, by rules and with no model. The map shows the databases,
brokers and vendor APIs that your services call, every function of the
register and Kubernetes deployments with their liveness. It counts the
critical functions behind each external peer and lists nodes that may be
one thing under two names, and a suggestion is never evidence. DORA gains
the Art. 8 rows, and `org.yaml` loads without a restart. There is no schema
change: the lake stays at v28, so 3.0.7 and 3.0.8 open the same lake. Read
the [3.0.8 release notes](docs/releases/3.0.8.md).

### Added

- Star Map: external peers. A database, a broker or a vendor API that a service calls, but that sends no span of its own, is a node `ext:<peer>`. Each `calls` edge to it is observed, with its call and error counts. The node is in the smallest environment of its callers and under its busiest caller.
- A client span that no span answers names its peer by the first of `server.service.name`, `service.peer.name`, `peer.service`, `db.namespace` and `server.address`, in lower case and without its port. `db.system.name` is only the technology of the peer, shown in the drawer, so two databases stay two nodes. The client spans of the runner services, `tumult` and `tumult-mcp`, name no peer. The map reads at most 5,000 pairs of caller and peer and says `truncated` when there are more.
- A called peer is a gap on the Star Map until a system of the same name has evidence.
- Star Map: the function register of `org.yaml`, read from the lake. Each active function is an entity with its tier, also when it sends no telemetry. It shows as declared, and as a gap when nothing tests it.
- A service that the register names `implements` its function: each service on the map that a `services` glob matches, and each name with no `*`, shown as a declared service when it sends nothing.
- Star Map: Kubernetes deployments from entity events, when `KRONIKA_ENTITY_EVENTS` is on. Each deployment is a workload, `wl:<namespace>/deployment/<name>`, joined to the manifest workload of that name or made new, and the services whose spans name its `k8s.namespace.name` and `k8s.deployment.name` run on it. With the flag off the map reads no entities, also none stored before. Hosts are not on the map yet.
- A new `liveness` field on every Star Map node says `live`, `expired` or `gone`. The map draws an expired or a gone workload dimmed with a dashed ring, and the tooltip and drawer say which.
- Star Map: concentration. An external peer counts the critical or important functions of the register that reach it: one of their services calls the peer, directly or through other services, in at most four calls. The count and up to ten function ids are in the `dora` block of the node; every other node keeps `dora: null`. The tooltip and drawer show the count, and the risk lens rings a peer that two or more of these functions reach. It supports a concentration review; it is not a count of ICT third-party providers.
- Star Map: "possibly the same". A new `possibly_same` field of `/api/starmap` lists nodes that may be one thing under two names: two services that report the same Kubernetes namespace and deployment, or two services, two external peers, or a service and a peer, whose names match once case, separators and one suffix such as `-svc` are left out. Shared call neighbours support a pair but never make one alone. The list holds at most 100 pairs and says `truncated` when there are more.
- The drawer of a node in such a pair lists the other node and the reasons. A pair is a suggestion, never evidence: it changes no node, edge, gap or score, nothing is merged, and a person decides.
- Risks: an external peer that nothing tests is an `untested_dependency` with the subject `external`, such as "payments-db is called by 2 service(s) but never tested", with the evidence `callers` and `calls`. Its id differs from that of a service of the same name. A run against a system of the peer's name, in any case, clears it and the gap. `/api/risks`, `/api/posture` and `/api/risks/{id}/recommend` list it, and the risk lens puts it on the `ext` node, never on a service of the same name.
- The risk list reads the calls to peers of the last 7 days, the default range of the Star Map. A map reads them in its own range, so a peer risk on a map always has its node.
- `tumult topology suggest` proposes a topology TOML: the declared topology as it is, plus each call between services it does not declare as a `depends_on` entry with a comment such as `# observed: 120 calls in 7d, 2 errors`. `--range` takes `24h`, `7d` (default), `14d` or `30d`, and `--output` writes the file. Calls to external peers are left out, since an import would make them services. Nothing is stored: an edge is declared only after a person imports the file with `tumult topology import`.
- `tumult topology suggest` asks the daemon (`--daemon-url` or `TUMULT_DAEMON_URL`, with `TUMULT_DAEMON_TOKEN`). With no daemon it reads a stopped lake read-only; beside a running `tumultd` it stops with the one-writer error and names `TUMULT_DAEMON_URL`.
- `GET /api/topology/suggest?range=` (Operator, unscoped principals only) serves the same file as `application/toml`.
- `tumult org check <FILE>` checks an org file offline with the two parsers of the daemon, the org tree and the function register. It prints how many units, assignments and functions the file declares, and exits `1` with the reason on an error. It opens no lake, so it works next to a running daemon.
- `POST /api/org` (Admin, no environment scopes) takes an org file, checks it the same way (400 with the reason), puts it in place of the daemon's org file in one step and reads it at once, so the next Star Map shows the new units and owners. The answer has the counts. A read-only org file, as the demo mounts it, or no org file, answers 409 with the reason, and nothing changes. The functions reach the lake at the next register reload.
- DORA: Art. 8 (identification) is in the requirement registry, version `2026.12`, for entities under the full framework. `dora.art8.1` asks for each registered function a verified record that cites it within the year, `dora.art8.4` reads the observed topology, and `dora.art8.2`, `dora.art8.3`, `dora.art8.5`, `dora.art8.6` and `dora.art8.7` are attestation rows. 8(3) and 8(7) spare microenterprises. Under the simplified framework every Art. 8 row is not applicable (Art. 16(1)).
- DORA: Art. 8(5) is an attestation row on critical or important functions. A provider is a party to a contract and an external peer of the Star Map is a technical endpoint, so the peers are not counted as evidence.
- DORA: a requirement row may carry a note for the reader. `GET /api/dora` and `GET /api/dora/{article}` return it as `help`, null for a row without one, and the evidence drawer of the DORA view shows it. The Art. 8(5) note says the Star Map peers can help find the links, but are not providers and are not evidence.
- Demo: the demo app sends a client span for each database query, with `db.system.name=postgresql` and `db.namespace=orders`, and reports in the environment `demo`, so the demo map shows the external peer `ext:orders`.
- Docs: a Concepts page, "Ideas from auto-ontology": what NVIDIA auto-ontology is, why Tumult took its ideas and not its software, and what 3.0.8 built.
- Docs: a reference page, "Star Map mapping", puts each node kind and relation next to OpenTelemetry, Backstage, Dynatrace and the DORA register of information. It lists the peer keys in order, the keys 3.0.8 does not read, and why an ext node is not a DORA provider.
- For developers:
  - `StarRel::ALL` lists every Star Map relation. A test fails when a kind or a relation has no row on the mapping page.
  - `scripts/proof/dora-score/otlp.py` takes `--kind client`, `--trace-id`, `--span-id` and `--parent-span-id`. Live proofs without docker: `scripts/proof/ext-peers/proof.sh`, `scripts/proof/topology-suggest/proof.sh` and `scripts/proof/dora-art8/`.
  - `make demo-check` sends the traces of the demo to the daemon of its Krönika stack through a second traces pipeline of the demo collector (`docker/docker-compose.demo-check.yml`), and sets the collector back at the end. The pipelines to SigNoz stay as they are.
  - `scripts/starmap-check.py --ext-peers` asks for an external peer of technology `postgresql` that a service calls, and for none that the runner calls or that is named after a system it tests. `make demo-check` passes it.

### Changed

- `GET /api/starmap`: every node has a `technology` and a `liveness` field, `null` unless a peer or entity events set them. An external peer that critical or important functions reach has a `dora` object. The answer has `possibly_same`, empty when there is no pair.
- `org.yaml` units and assignments reload without a restart. The daemon reads them on each reload of the org file (every minute, `KRONIKA_REGISTER_RELOAD_INTERVAL`), as it reads the function register. An edit shows on the Star Map, in `/api/scores/tree` and in new reports, and a changed file clears the Star Map cache.
- A refused `org.yaml` keeps the units and assignments of the last valid file, as it keeps the register. With no valid file to keep, as at start, the units of the refused file are used when they are valid on their own, else the tree is empty. The start log line `invalid org file; using empty tree` is gone; a refused file is logged once as `org file refused`, with the reason.
- `tumult topology import` replaces the declared services too, not only the edges. A service that the new file leaves out is no longer declared, so `tumult topology map`, `tumult topology suggest` and the MCP topology tools stop showing it as declared, and its node is deleted when nothing else links to it. A service that a run targets keeps its node, its runs and their evidence, without the owner and tier of the old file.
- Star Map owners: the register's `org_unit` owns a function after telemetry and the `org.yaml` assignment. `owner_conflict` also flags an owner outside that unit; a team inside it agrees. A service that the register maps to two functions is not flagged as reporting two entity ids.
- DORA: `dora.art28.8` (exit plan tested) binds critical or important functions only, as Art. 28(8) does. A function of the tier `other` no longer counts against it.
- DORA: a full-framework entity carries seven more rows from the first day scored with the registry `2026.12`, so its coverage and its unknown share move until records cite the new rows. For example, coverage 0.94 and an unknown share of 0.05 become 0.87 and 0.15, while level 4 and index 4.44 hold. Stored days keep the registry version they were scored with.
- Docs: the Star Map guide and the Star Map data page cover the new sources, with two new pictures: an external peer with its drawer, and the "Possibly the same" list. The DORA score guide has the Art. 8 rows and the scope of `dora.art28.8`. The two C4 views and the Star Map flow show the org file reload, `POST /api/org`, entity events, the register and the peer reader.
- README and landing page: a section "The Star Map finds what you did not declare" shows an external peer, a critical function with no telemetry, the "Possibly the same" list and a deployment that is gone.
- For developers:
  - The call statement of the Star Map moved to `tumult_lake::calls`, so the map and the suggestion read the same calls.
  - The web layout puts external peers on ring 5 with workloads, as the server does.
  - Dependencies: libc 0.2.191. CI: actions/deploy-pages 5.0.1.

### Fixed

- A function marked `retired: true` in `org.yaml` is stored as inactive, so the DORA view, the evidence pack and the DR history leave it out, and an export of the register writes the mark back. Before, it was stored as active. A function retired in a later edit turns inactive at the next sync, and one brought back turns active again, with the same register code.
- `tumult topology import` runs in one transaction: an import that fails leaves the declared topology as it was.
- The DORA view says that only the Art. 28(3) row is unknown while the register of information is not connected, not every Art. 28 row.
- For developers:
  - The timing tests that could fail on a slow CI runner wait on what the probe saw, not on a fixed time, and the open of a missing store counts its pauses instead of timing them.

## [3.0.7] - 2026-12-01

This release puts the SQL of the lake on one standard. The lake runs its
schema steps from a ledger, copies itself before an upgrade and has one
writer, every value in its SQL is bound, one pass rate rule holds on every
surface, the DORA score keeps the inputs of each stored day, and ingest is
faster. The lake moves from schema v26 to v28 on first open, and a 3.0.6
build refuses it after that, so back it up first. Read the
[3.0.7 release notes](docs/releases/3.0.7.md) before you upgrade.

### Added

- Before an open upgrades the schema of a lake, it copies the lake file next to it, named with both versions, such as `lake.duckdb.v26-to-v28.bak`, and logs `lake.upgrade_copy.made`. The copy is the file as the older build left it, so that build opens it. Tumult keeps one copy: the one before the last upgrade. A new or up-to-date lake gets no copy, and when the copy fails, the open stops and the lake is not changed.
- DORA score: a history of its inputs (DORA gap G11). The lake keeps each version of the function register (`ict_register_history`) and each set of house parameters (`house_params_history`). Each stored day of `requirement_status_daily` and `maturity_daily` names the register version, the parameters hash and the requirement registry version it was scored with, so an auditor can see which RTO, tier or weight gave a past day its status. Days stored before show `not recorded`.
- `GET /api/maturity`: each `history` point has `register_version`, `params_hash` and `registry_version` (`null` for a day stored before 3.0.7), and today names the register and the parameters in force. The DORA view shows the register version of each quarter in its history table.
- The DORA evidence pack has a section "Inputs of the stored days": runs of stored days with the register version, the first 12 characters of the parameters hash and the registry version.
- Prune keeps every register version and parameter set that a kept day names, the newest of each, and what was first used inside the 800-day window of the daily rows. Both new tables are in the portable lake export and in the backup.
- Docs: a page on the lake and its upgrades (Operate): the schema version of each release, the ledger, the steps, the copy before an upgrade, what to do when an upgrade fails or a lake is too new, and one writer per lake, with two diagrams.
- Docs: a Star Map data page. It shows where each part of the Star Map comes from, whether it arrives in batch or in real time, what sends it and how soon the map shows it, with two new C4 diagrams and three pictures.
- For developers:
  - A SQL guide for contributors (Reference): where SQL lives, bound values, the shared rules of the lake, the query builder, how to add a schema step, the SQL corpus and store errors.
  - A kept catalog of a fresh lake, `tumult-lake/tests/golden/catalog.txt`: a schema change is a diff of that file in review. `TUMULT_BLESS=1` writes it again.
  - The six schema shapes that releases shipped (v8, v9, v13, v15, v21 and v26) are SQL fixtures in `tumult-lake/tests/shapes`, made from their release tags by `scripts/build-lake-shapes.py`. A test upgrades each, with seed rows, and requires the catalog of a fresh lake and every row.
  - A SQL corpus per crate, `tests/golden/sql-corpus.sql` of tumult-lake, tumult-graph and tumult-api: every statement, prepared on a fresh lake and linted by sqlfluff in CI and `make precommit`. See CONTRIBUTING.md, "The SQL corpus".
  - `scripts/check-sql-quoting.py` fails on a value quoted into SQL by hand. It runs in CI and `make precommit`.
  - `tumult_lake::query` renders a sea-query statement for DuckDB and binds its values. A value of a kind it does not cover is a typed `UnsupportedValue`, never a panic.
  - A store error has a kind (constraint, catalog, conflict, I/O, lock, fatal, not found, refused, other) and `is_fatal()`. A refused run transition and a refused approval decision are typed.
  - `cargo run -p tumult-lake --example writer_batch_cost -- <dir>` times the four kinds of ingest batch.
  - Krönika docs pictures: `npm run shots:star-map` and `npm run shots:safe-lake`. `SHOTS_PORT` moves the preview server off port 4174.
  - New dependency: `sea-query ~1.0`, with no default features (no dependencies of its own, MIT or Apache-2.0, MSRV 1.88).

### Changed

- Lake schema v28 (from v26). Step 27 writes the default of `approval_requests.break_glass` again, so a lake first made by 2.19.0 to 2.22.0 has the same catalog as a new lake. Step 28 (`V28__score_input_history.sql`) keeps the inputs of the DORA score. A 3.0.6 build refuses a v27 or v28 lake: back it up before the upgrade.
- The lake runs its schema steps from a ledger. The new table `schema_ledger` records each step that ran: its number, name, the SHA-256 of its SQL, when it ran and the Tumult version that ran it. An open runs only the steps the ledger lacks, each in one transaction with its ledger row and the version in `schema_meta`, so a step that fails leaves the lake as it was. The open of 3.0.5 is frozen as step 26, "converge to v26", and a new lake runs the same steps from step 26 on.
- An open that fails a schema step names the step, its name and the cause, and the daemon and the CLI print it. An open refuses a lake whose ledger names a step this build does not know, or a step whose SQL has changed since it ran.
- One pass rate everywhere. `tumult analyze`, the recommendations report, the MCP tool `tumult_coverage` and the TUI count runs by the run verdict, as the web does. An aborted or interrupted run proves nothing and is no longer a failure, so the CLI and MCP pass rates match the Overview page. `tumult analyze` and the recommendations report give the pass rate, and the `tumult_coverage` line reads `Pass rate: 50% (1 passed, 1 failed, 2 with no evidence)` (it read `Pass rate: 1/4`), with `pass_rate` in its structured summary.
- `tumult compliance`, the MCP tool `tumult_compliance` and the GameDay score follow the same rule: the pass rate is the share of the runs that passed among the runs that passed or failed. The compliance line names the runs, for example `Pass rate: 50.0% (1 passed, 1 failed, 2 with no evidence)`. With no run that passed or failed, the pass rate is `none` (`null` in the MCP answer), the compliance verdict is `NON-COMPLIANT` and a GameDay scores 0. GameDay journals already stored keep the score they were written with.
- `/api/ask` shows the scoped SQL with placeholders (`target_environment IN ($1)`) where it showed the names of the scopes.
- The daemon stores ingest batches faster: the statements of the single writer are prepared once per connection, not once per batch. On a new lake, batches of 32 spans, logs, metric points and entity events store 9 to 14% more batches per second, and batches of 8 rows 22% more. Span batches are about 12% faster and batches with entity events about 20%; log-only batches gain under 5%.
- The one-time sightings backfill of an older lake runs about twice as fast (a month of versioned spans: 14.5 s before, 7.4 s after).
- README and landing page: a section "A safe lake" shows the open of a lake to write, the DORA history and the pass rate per target.
- Docs: the architecture page names the ledger, the writer lock and the shared database of the lake. `/readyz` in the docs shows schema 28, and the deployment and backup pages say that a read works beside the daemon and that a write or a backup stops with an error.
- For developers:
  - Every value reaches the lake as a bound parameter. The 26 places that quoted a value by hand and the quoting helpers of the API (`sql_string`, `sql_contains`, `sql_ieq`) and of the reports are gone. A scope binds each name (`target_environment IN ($1, $2)`), and backup, export and legacy import bind their file paths (`ATTACH ?`, `COPY ... TO ?`).
  - SQL passed straight to `execute` or a query is a named const (the `sql` module of tumult-lake, `src/sql.rs` of tumult-api), and SQL built with `format!` is a named builder function. No statement changed.
  - The readers whose filters a request chooses build their SQL with sea-query 1.0 (Postgres builder only): the experiments list, traces, logs, runs, events, raw metrics and the overview. Time windows, bucket widths, cursors and limits are bound too, and the answers are the same.
  - The runs list has one statement for every user, and `GET /api/timeseries` binds its window.
  - The lake holds one rule each for the environment of a run (`run_environment_sql`), its root (`run_root_sql`) and the completion join (`run_completion_join_sql`), and the API and the compliance reports use them.
  - The analytics store and the locked reader of `/api/ask` know a lock conflict by its kind (`StoreErrorKind::Lock`), not by its message.
  - The transitions of a run read their state lists from the `run_state` sets.
  - The corpus lint reads both `?` and `$1` (`.sqlfluff-corpus`). Four statements that sqlfluff 4.4.0 cannot parse (ATTACH, DETACH, COPY FROM DATABASE and the MAP literal) stay in the corpus as comment lines with their reason.
  - The regex lint `scripts/lint-embedded-sql.sh` and its kept file are gone: the lake corpus holds every statement they covered.

### Fixed

- One writer per lake. A running `tumultd` holds a lock on the file next to its lake, `lake.duckdb.lock`. Every command that writes the lake stops at once with an error that says the lake is in use: `tumult run` with a local lake (before its first step), `import`, `topology import`, `chaosgraph coverage-gaps --refresh`, `store backup`, `store restore`, `store purge`, `store import-legacy`, `store migrate`, `autopilot once`, `approve`, `deny`, `notify-change`, the `agentic` commands, the write tools of `tumult mcp serve`, `tumultd import`, `tumultd create-admin` and a second `tumultd`. Before, these could write the daemon's lake and exit 0. The lock goes with the process, also on a crash.
- `tumult store stats` and `tumult autopilot export` only read the lake, and now open it read-only, so they work beside the daemon like the other read commands.
- One DuckDB database per lake in a process. Two writers in one process opened two databases on one file, and the writes of one could be lost. A reader beside a writer dropped the file lock of DuckDB. Readers of other processes still work beside the daemon.
- `tumult store restore` refuses a backup of a newer schema than the build knows, with a clear error, and restores nothing. An older backup restores, and its first open upgrades it.
- The label filter of `tumult chaosgraph query` and the MCP tool `tumult_chaosgraph_query` matches `%` and `_` as themselves. A search for `50%` also found `500`.
- Ask: the curated answers to "Which experiments failed?", "Experiments per day" and "Show recent experiments" list a run stored only as a journal, as the experiments card counts it.
- Performance verdicts: `GET /api/perf/{target}` and the target list of `GET /api/perf` count a load run stored only as a journal. A verdict can change where such runs exist.
- The R3 game-day report can be made for a run stored only as a journal (it was a 404). It says that it has no steps and that the rollback is not known.
- Approvals: a decision on a run whose approval request is gone answers 404, and a change that conflicts with stored data answers 409. Both were 500.
- A run whose claim fails in the store is marked failed with the reason. It stayed waiting until the daemon restarted (ING-9).
- The daemon rebuilds its lake connection after a fatal store error, also when the failed write gives only text. The "FATAL" text match is gone.
- For developers:
  - The first open of a lake at v4 keeps `run_registry.kind` and `runs.gameday_id`. No release shipped v4.
  - A transaction of the lake writer whose ROLLBACK fails too logs that failure.

### Security

- `cross-spawn` 7.1.2 in the web toolchain for GHSA-ghv9-86vm-4v8m (command injection on Windows when it spawns batch files). It is used at build time only, and is not in the shipped binaries.

## [3.0.6] - 2026-11-30

A security release. The SQL guard of `/api/ask` checked only the first
table of a FROM list, so a viewer who could steer the model could read
tables outside the allow-list, such as the auth and webhook tables, or rows
of another environment. Releases 2.19.0 to 3.0.5 are affected; upgrade if
`/api/ask` is on with an LLM and viewers have access. The lake stays at
schema v26, so there is no migration. Read the
[3.0.6 release notes](docs/releases/3.0.6.md).

### Security

- `/api/ask`: the SQL guard checks and scopes every table that generated SQL names, not only the first table of a FROM list, and reads quoted names, CTEs and DuckDB's other ways to name a table as DuckDB does. A viewer can no longer read tables outside the allow-list, such as the auth and webhook tables, through a question. Releases 2.19.0 to 3.0.5 are affected.
- `curve25519-dalek` 5.1.0 for RUSTSEC-2026-0620, a scalar multiplication bug in its AVX-512 backend. Tumult uses it through the SSH client.

### Changed

- `GET /readyz` of `tumultd` answers JSON when the daemon is ready: `status`, `schema` (the schema version of the lake), `engine` (the DuckDB version) and `storage` (the storage format of the lake file). The status codes are the same as before.
- The workspace pins `duckdb` with a tilde, `~1.20000.2`, so a lockfile update cannot move the DuckDB engine. Dependabot proposes a duckdb update in a pull request of its own and never merges it by itself.
- Dependency updates: clap 4.6.7, prost 0.14.6, clickhouse 0.15.2 and the serde and serde_json updates of the demo crates.

### Added

- When the lake opens, it logs `lake.store.opened` with the schema version, the DuckDB engine and the storage format of the lake file.

## [3.0.5] - 2026-11-25

This release gives Krönika, the web UI, one standard look. Every colour and
size comes from one set of design tokens, and the CLI HTML report, the docs
site and the landing page take their colours from the same set. Krönika
meets WCAG 2.2 AA contrast in both themes, works on a phone and by
keyboard, and has fewer, even sizes. Two new Concepts pages explain the
kinds of testing and the regulations they give evidence for. The lake stays
at schema v26, so there is no migration. Read the
[3.0.5 release notes](docs/releases/3.0.5.md) to see what looks different.

### Added

- Krönika: design tokens in the W3C DTCG 2025.10 format, in `web/tokens/`, are the one source of colours, type, spacing, radii, border widths and layers, with a light and a dark theme and dark as the default. Every token says what it is for, and the pages and charts use them in place of raw values.
- Krönika: `npm run build:tokens` writes the tokens into `tokens.css` for the pages, `tokens.gen.ts` for the charts, the colours of the CLI HTML report, of the docs site and of the landing page, and the swatches and the scale picture of the UI standard page. It fails with a clear message on an unknown alias, a loop of aliases, a missing type or a bad value, and CI fails when a committed output is not what the tokens give.
- Krönika: a small set of components that every page uses: `Badge`, `PageHeader`, `Panel`, `Segmented`, `Tabs`, `Drawer` on a native `<dialog>`, and `State` for an empty, error or loading part. The rules that many pages shared, such as buttons, chips, hints, meta tiles and forms, live once in `web/src/lib/theme.css`. Scan tests fail on a part built by hand.
- Krönika works on a phone. Below 900 px the side bar folds behind the Menu button of a top bar. Escape, a link in the menu or a tap outside it closes the menu. A wide table scrolls inside its panel, so no page scrolls sideways at 390 px, and tiles, cards and form fields go to fewer columns.
- Krönika: a keyboard opens every row that a click opens. A row has a link or a button in the cell that names it.
- Krönika: every field has a name that a screen reader says, every page names itself in the browser tab, such as "Runs · Krönika", the first Tab stop is a link past the navigation to the main content, and the navigation marks the page you are on.
- Krönika: a field shows a ring in the accent colour when the keyboard moves the focus to it.
- Krönika: a drawer closes on Escape and gives the focus back to what opened it. The DORA evidence drawer is modal: the page behind it waits until it closes.
- Krönika: the Manual and Scores pages have real tabs. The arrow keys, Home and End move between them, and the URL keeps the tab.
- Krönika: every group of buttons where one is chosen, such as the time range, has a name and says which button is pressed.
- Krönika: an error on a page is an alert, so a screen reader says it at once, and a loading block is busy and holds the hidden word "Loading".
- Krönika: what a colour said alone, words say too. An approval that lapses within the hour reads "soon", an RTO or RPO over its target reads "missed", and an Ok or Error span in the waterfall has a mark.
- Krönika: the Reports page makes the DR test report (R4) of a target over 90 days, 1 year or 3 years, and the DR exercise report (R5) of a submitted or verified manual record.
- Krönika: a manual DR test on the DR page links to its own record, and an open manual record names the plan scenarios it tested.
- Docs: a UI standard page in the reference. It shows where the values of Krönika live, the colour roles with light and dark swatches, the contrast rule, the type, spacing and radius scale, the components, the states, keyboard and names, the phone layout and the checks a change must pass, with a picture for each part.
- Docs: a Concepts page on the kinds of testing. It sets chaos, robustness, disaster recovery and load side by side: the question each asks, what it breaks and measures, when to run it and how Tumult runs it, with two combined examples.
- Docs: a Concepts page on regulations and standards. It says what DORA, NIS2, ISO 22301, ISO 27001, SOC 2, PCI DSS and Basel ask, and which kind of test gives evidence for each, as a matrix.
- Tests: a style snapshot of every Krönika page, in light and dark, 1440 and 390 px wide, and of 12 states that a click or the data opens. CI fails when a computed style moves, until the baseline is written again with `STYLE_SNAPSHOT_UPDATE=1`.
- Tests: browser smoke tests for the nine pages that no browser test opened: Approvals, Ask, Author, a new experiment, Events, Login, Schedules, Users and Webhooks.
- Tests: a contrast test checks each pair of colour tokens in both themes and names each pair under its bar with its ratio.
- Tests: a style lint, `npm run lint:styles`, fails on a raw colour, size or spacing in `web/src/` that the allow list `web/style-literals-allow.txt` does not hold. The list holds 9 values, each with its reason, and only shrinks.

### Changed

- Krönika meets the contrast of WCAG 2.2 AA in both themes. Text is 4.5:1 or more on every surface, and fields, fills, bands and chart colours 3:1 or more on their panel. Faint text, the status colours of light, the fail colour of dark, field edges, badge tints, bands, two DORA statuses and six Star Map colours move just enough.
- Krönika: a primary button and the chosen segment have white text on a mid blue in light, as in dark. Two colour roles are new: `on-accent` for the text on the accent fill and `border-input` for the edge of a field.
- Krönika: dim text in the light theme is darker, `#3b4751` (was `#5b6772`), so text, dim text and faint text are three clear steps. The CLI HTML report, the docs site and the landing page take the same colour.
- Krönika: a badge tint is mixed with the panel, so a badge has one colour on every surface and keeps its contrast on a hovered row.
- Krönika has fewer sizes. Text has four body sizes (11, 12, 13 and 14 px) and three display sizes (18, 24 and 32 px), in place of eleven. Spacing is on one 4 px scale, and corners are 2, 4 or 6 px, a pill or round.
- Krönika: every page moves a little on purpose. Body text and the links of the navigation are 13 px, badges are 12 px, and most gaps and paddings grow by 2 px.
- Krönika: a word of one kind has one colour on every page. A `low` finding is grey (it was amber in the Star Map drawer), `medium` amber, `high` and `critical` red.
- Krönika: the Events page colours an event named after a run state as that state: `aborted` is grey, `deviated` and `halted` red, `rollback_pending` amber. Before, `aborted` was red and the others grey.
- Krönika: in the Star Map drawer an `inconclusive` objective and a `submitted` manual record are amber, as on the run page and the Manual page.
- Krönika: the Logs page reads the OTel severity names. `ERR`, `ERROR2` to `ERROR4` and `FATAL2` to `FATAL4` are red, `WARN2` to `WARN4` amber and `INFO2` to `INFO4` green, on the Logs page and in the log lines of a trace.
- Charts: in light, every series colour is 3:1 or more on the white panel. The first series is the accent of the theme, and the Okabe-Ito orange, sky blue and yellow are a darker shade. The Performance compare lines, the run evidence charts, the extra Metrics series and the light CLI HTML report change. Dark charts look as before.
- Charts take the font of the page and their sizes and colours from the tokens, and follow the theme through one observer.
- CLI HTML report: its colours come from the tokens, under the names of Krönika. In light the ok, warn and fail colours are a little darker, and in dark the fail colour is a little lighter. A Rust test fails on a chart colour name that the report does not have.
- Docs site and landing page: their colours come from the tokens. Three code colours of the docs stay darker than the status colours of Krönika, for 4.5:1 on the code panel.
- Krönika: the breakpoints of the layout have names (xl, lg, md, sm) in `theme.css`, and a test fails on a media query at any other width.
- Krönika: the DR filters take the names of the periods from the same list as the Reports page.
- Docs: the Concepts page has the words of 3.0, such as kind of test, verdict, DR test, RTO, RPO, manual record, DORA score and plan scenario, and points to the two new pages.
- Docs: all 44 Krönika screenshots are taken again on the 3.0.5 look. The Krönika pages show the Overview in the dark theme, and say where the theme button is and that the side bar folds behind a Menu button on a small screen. `scripts/docs-shots/shots.json` takes `"theme": "dark"` for a picture in the dark theme.
- `web/README.md` is shorter and true: how to build and test and where things are. It points to the UI standard page for the standard.
- README and landing page: a "One look" section shows the colour swatches, the Overview in light and dark and the Runs page on a phone, and both link the two new Concepts pages.

### Fixed

- Krönika no longer shows the dark theme first to a user who chose light. A small static script puts the saved theme on the page before its first paint, and `auto` on a system in light mode is light from the first paint too.
- Krönika: the plan scenario table of the DORA view fits a wide screen. A row header of a data table now reads as a cell and wraps. At 1440 px it cut the header of the third function.
- Krönika: the DORA view names the rows of Delegated Regulation (EU) 2024/1774 "RTS 2024/1774" on the heatmap axis, in its tooltip, in the article list and in the heatmap table. It said "Art. rts1774".
- Krönika: the note of the plan scenario table says "Row ... is scored" for one row. It said "Rows ... are" for one.
- Krönika: the head of a GameDay says "MTTR target 30s for a run with no RTO target", as a run with its own `rto_target_s` is judged against that since 3.0.4.
- Krönika: when a group of buttons wraps on a phone, each row starts with one line.
- Krönika: the password fields of the Users page look like the other fields.
- Krönika: on the Traces page, equal p95 and p99 lines no longer print one name over the other.

### Security

- `kube` 4.2.1 for RUSTSEC-2026-0600 (with the `openssl-tls` connector, a configured cluster CA did not limit which server certificates were trusted). Tumult builds kube with rustls, so it was not affected.

## [3.0.4] - 2026-11-25

This release tests disaster recovery (DR) for real, with evidence and
reports. A DR run measures its RTO from the outage its probes saw and its
RPO from data it wrote before the fault, and a run that does not come back
fails. A DR exercise that people run by hand is a full record, with a plan,
files, sign-offs and an audit trail. A new page and three reports show the
DR tests of each target. The lake moves from schema v21 to v26 on first
open, and a 3.0.3 build cannot open it after that. Read the
[3.0.4 release notes](docs/releases/3.0.4.md) before you upgrade.

### Added

- Experiments: a `recovery` block sets how long a run watches for recovery after the method (`window_s`, default 30, at most 3600) and how often it reads the probes (`interval_s`, default 1). `tumult run --recovery-window <SECONDS>` sets the window for one run. The CLI, the daemon, MCP runs and GameDays use it. A window that is not above 0, longer than an hour or shorter than its interval is refused, and an RTO longer than the window logs `recovery.window.shorter_than_rto`. A file without the block runs as before.
- Journals: `post_result` records `impact_observed`, `outage_started_at_ns` and `recovered_at_ns`. A verdict has `recovered` and an optional `reason`, shown in the run summary, the HTML report and the run page ("at least N s, not recovered", or the reason).
- RPO: a run measures the seconds of committed writes it lost. A step writes markers before the fault, and a steady-state probe with the new tolerance `type: number` reads them back after the recovery and prints the seconds lost. An `rpo` objective on `probe.<name>.lost_s` judges that number, and `rpo_measured_s` is filled for the run, the lake and the reports. A sample of a `number` or `range` probe keeps the number it printed (`probe_samples.reading`).
- Robustness: three objective metrics read the windows of an oha load. `load.p95_drift_pct` and `load.error_rate_drift` judge how far a soak drifts, and `load.spike_recovery_s` the seconds until the p95 is back within 1.2 times the p95 before a spike. A spike takes `sample_interval_s` to cut its stages into windows. Too few windows is `inconclusive`, and a p95 that is not back by the end of the load breaches.
- Estimates: `analysis.estimate_recovery_delta_s` is the measured RTO minus `expected_recovery_s`, and `analysis.estimate_data_loss_correct` says whether `expected_data_loss` matches the measured RPO ("Data loss as expected" in the HTML report).
- Telemetry: the root span of a run carries `resilience.outcome.impact_observed`, `rto_target_s`, `rto_state`, `recovered`, `rpo_target_s`, `rpo_measured_s` and `rpo_state` when the run has the fact. The HTML report header names the target and its environment.
- PostgreSQL plugin: the DR steps `backup` (`pg_dump -Fc`), `restore` (drop, make again and `pg_restore` in one transaction), `stop-primary` with its rollback `start-primary`, `promote-replica` (`pg_promote`), `write-markers` and the probe `markers-lost`.
- Manual records hold a DR exercise: the RTO and RPO planned and actual, whether the data was verified after the recovery, the participants with their roles, the steps in order, actions with owners, due dates and a severity, and links to what was tested. The new exercise types `restore` and `backup` count as DR by default (`manual_kinds`). A record names its tester and whether internal or external, and a TLPT record keeps its attestation and test summary report references.
- Manual plans: an exercise can be planned with an owner and a due date (`/api/manual/plans`). A verified record that names a plan and tests what it planned fulfils it. A DR plan with no interval is due every 365 days, and a plan past its due date is the risk finding `manual_exercise_overdue`.
- Manual sign-off: verifying a record is a sign-off. `manual_required_signoffs` in the `score:` section of the org file sets how many approvals, each by another user, an exercise type needs (one when not listed). The user who entered or changed a record may not sign it off, and one user signs once.
- Manual evidence files: `POST /api/manual/experiments/{id}/attachments?name=<file name>` takes a PDF, PNG, JPEG, text, CSV or JSON file of at most 25 MB, its type read from its bytes. Tumult keeps it once, by its SHA-256, in `attachments` next to the lake database, and serves it as a download with `X-Content-Type-Options: nosniff` and `Content-Security-Policy: sandbox`. The lake export, `tumult store backup` and `tumult store restore` carry the files, hash-checked.
- Manual audit verify: `GET /api/manual/experiments/{id}/audit/verify` and `GET /api/manual/plans/{id}/audit/verify` check the seal, the chained audit rows (`link_hash`), the sign-offs and the files, and name each problem by its table and row.
- CLI: `tumult manual` lists and shows records, creates a draft from a TOON or JSON file, submits, signs off, attaches a file or a link, verifies the audit trail (exit 1 when it is not ok), and lists, shows, creates and cancels plans. Every read takes `--format json`.
- MCP: `tumult_manual_list`, `tumult_manual_get`, `tumult_manual_create_draft` and `tumult_manual_plans_list`. No MCP tool submits, signs off, verifies or attaches evidence: an agent may draft, a person signs. The MCP server has 44 tools.
- Krönika: the Manual page records a DR exercise end to end, with the plan it fulfils, the planned and actual RTO and RPO, people, steps and actions. New tabs list the Plans, overdue ones marked, and bring back the JSON Import. An open record shows its files with type, size and SHA-256, takes a file or a link, takes a sign-off and says how many are still needed, and runs the audit verify.
- Lake: the view `dr_tests` has one row per DR test, a run of kind `dr` or a submitted or verified manual DR record, with the RTO and RPO planned and measured and a verdict (`met`, `breached`, `not_recovered`, `not_measured`). A due register gives each target its last DR test, its interval, its next due date and a state (`ok`, `due`, `overdue`, `never_tested`).
- API: `GET /api/dr` gives the DR view of each target and its DR tests of a period, with the filters `target`, `environment`, `from` and `to` (Viewer).
- Krönika: a Disaster recovery page (`/dr`) shows the due register of each target, a chart of its RTO and RPO over time, and its DR tests, automated and manual. The Star Map drawer of a system links to its DR page and to its manual records.
- Reports: the DR test report (R4) of a target over a period and the DR exercise report (R5) of one manual DR record, through `POST /api/reports/v2/generate` (`dr-test`, `dr-exercise`) and `tumultd report --template`.
- Risks: `recovery_not_measured` (a target declares an RTO and none of its DR runs of the last 30 days measured a recovery), `rpo_missed` (a run or a verified record lost more data than its RPO allows) and `dr_test_overdue` (a target past the due date of its next DR test, with no planned exercise that covers it).
- Trend: `tumult trend` and the MCP tool `tumult_trend` take `rto_measured_s`, `rto_margin_s`, `rpo_measured_s` and `rpo_margin_s`. A run that did not recover is a point marked "not recovered", with the time it watched as a bound. `tumult trend --format json` prints the points, the summary and the counts.
- DORA: the 13 plan scenarios of Delegated Regulation (EU) 2024/1774, such as `cyber_attack`, `backup_restore` and `power_outage`. A run names the scenarios it tests in `regulatory.scenarios`, a manual record in `scenarios`, and an unknown id is refused with the nearest one. The requirement registry (`2026.11.2`) gains `rts1774.art26` for the full framework and `rts1774.art39` for the simplified one. `GET /api/dora` and the DORA view show each scenario of each critical or important function as passed, failed, overdue or missing.
- Examples: `postgres-restore-rpo` measures an RPO for real in the demo. It writes markers, backs up, writes markers for 4 more seconds, drops the database and restores the backup. `postgres-failover` stops the primary and promotes the new streaming standby `demo-postgres-standby`.
- Demo: `make demo-check` runs both DR examples on a fresh Postgres pair and prints the RTO and RPO each measured, and checks the score of the demo GameDay. `scripts/dr-check.py` then asks the daemon of the demo for the DR page, a DR test report, the evidence pack and the plan scenarios.
- Images: the `tumult` image has the PostgreSQL 16 client (`postgresql-client-16`) for the PostgreSQL plugin.
- Docs: a guide to DR and robustness tests (`docs/guides/disaster-recovery.md`), and new pictures of the DR page, a DR run, the DR reports and the plan scenarios, made from real runs and records.
- Tests: an examples lint refuses a steady-state probe that writes or repairs, a `kind: dr` example whose method breaks nothing, and an RTO longer than the recovery window. The shipped experiments test runs the regulatory check of `tumult validate` on every shipped file.

### Changed

- RTO: the clock runs from the first failing read of a steady-state probe after the method started to the first passing read after the last failure. It ran from the end of the method, so an outage inside the method measured 0 s. `post_result.recovery_time_s` keeps its meaning.
- A run whose probes never failed saw no outage. It has no `mttr_s`, its RTO is `inconclusive` with the reason "no outage observed", and it is no evidence of recovery. The overview MTTR, the executive and GameDay reports and `metrics/mttr.yaml` leave it out. They counted it as 0 s.
- JUnit: one test case per objective. A breached blocking objective, such as the RTO, fails its case and so the CI job. An objective the run did not measure is skipped, and a major or minor breach passes with a note. The suite has `errors` and `skipped` counts.
- `tumult validate` refuses an objective whose kind its metric does not measure, an `rpo` objective on any metric but `probe.<name>.lost_s` or with an operator other than `lte`, and a `${...}` that nothing fills. It takes `--var KEY=VALUE` like `tumult run`, and the MCP tool `tumult_validate` runs the same check. The kind check also runs when a run starts.
- GameDays and `tumult compliance` judge each run against its own `rto_target_s`, else the `scoring.mttr_target_s` of the GameDay or 30 s. A run that measured no recovery is left out, or is a failed recovery under `scoring.recovery_required: true`, which nothing read before. A GameDay where no run measured a recovery has no recovery score ("not measured"); it had 1.0.
- Risks and scores: a run that did not recover raises `recovery_target_missed`, gives 0 to the recovery part of the resilience score and fails DORA Art. 12(6). A verified manual record counts against its own RTO and RPO.
- DORA: Art. 11(6) switchover, Art. 12(2), Art. 16(1)(f) and RTS 2024/1774 Art. 40 count a run only when it ran a `backup`, `restore` or `promote-replica` step of the PostgreSQL plugin, read from its trace or else its definition. A run whose step failed is a failed test.
- DORA: a requirement id has one form, the registry id (`dora.art24.6`). A manual record or an experiment file that names a DORA id the registry does not know is refused with the nearest id. The older forms still read.
- Estimates: the estimate of a run is judged by the outcome it measured. A fault with no effect that was expected unaffected scores 1.0 (it scored 0.0), and a run whose method failed or that was stopped has no estimate accuracy.
- Manual API: a field it does not know is refused with 422 on every body, and a self review answers 422 (it was 400). A draft is no longer on `GET /api/experiments`. The seal of a record also covers its id, its entry time, the reviewer, the review and the DR detail (`hash_version` 2); a record sealed before keeps version 1 until its next change.
- Evidence pack (R2): the DORA matrix comes from the requirement registry and the DORA score (it said "Unmapped"), each test gives its kind, RTO and RPO, and "Independence verified: N of M tests name an external tester" replaces the line that independence was not verified.
- `run_roots.recovery_time_s` of a run stored as a journal is its `mttr_s`, so a run without objectives counts in the overview MTTR.
- Examples: `checkout-spike-oha` is `kind: robustness` and runs 2 s windows, and `checkout-soak-oha` has a p95 drift objective. `k8s-zone-failover` watches for 180 s, longer than its RTO of 120 s, reads its node from the configuration entry `zone_a_node`, and has no blocking `post-availability` objective.
- Demo: the steady-state probes of the Krönika experiments only read, and controls or steps set the stage. Each fault is held long enough for a probe to see it.
- Docs: `scripts/docs-shots/shoot.sh` builds its image with at most 12 GB of memory and CPUs 0 to 7 (`DOCS_SHOTS_BUILD_MEMORY`, `DOCS_SHOTS_BUILD_CPUS`).
- Lake: schema v26 (from v21) adds the manual DR record, `probe_samples.reading`, what a DR run measured, the view `dr_tests` and the plan scenarios. A lake migrates on open, and a 3.0.3 build refuses it.

### Deprecated

- The Redis action `simulate-failover`. It is now `simulate-hang`, a `DEBUG SLEEP` hang. The old name still runs and writes a deprecation warning to the step.

### Fixed

- A DR run that never recovers breaches its RTO, with the time from the outage seen to the end of the watch as the least it was. It was inconclusive, so never recovering scored better than recovering late.
- The DR examples tested no DR. `postgres-failover` killed idle connections and killed none, and the probes of five Krönika experiments repaired what they checked. The demo GameDay now scores `PARTIAL` with a recovery of 0.75; it scored `NON-COMPLIANT` with 0.00.
- Demo: the old `api-worker-freeze` probe started a heartbeat worker that no step stopped. The worker now starts and stops with the run.
- macOS: a script that timed out or was stopped could leave a child alive. Its process group now gets SIGKILL again after the shell is reaped, until no process is left (at most 100 ms).
- `tumult trend --metric <unknown>` prints the error only, not `Loaded N journal(s)` first.

### Security

- `cookie` 0.18.3 for RUSTSEC-2026-0594 (private cookie nonces could repeat in a process that forks). Tumult uses no private cookies of this crate.
- `arrow` and `parquet` 60.2.0 for RUSTSEC-2026-0595 (bloom filters written as plaintext into encrypted Parquet files). Tumult writes no encrypted Parquet.

## [3.0.3] - 2026-11-22

This release makes the docs short, light and true, with a picture for each
idea, and CI checks them against the code. It also starts child processes
one at a time on macOS, names each score for what it is, and removes code
that nothing used. There is no schema change, and the lake stays on v21.
Read the [3.0.3 release notes](docs/releases/3.0.3.md) before you upgrade.

### Added

- Docs: new pages for one task each: Your first experiment, Runs and approvals, Variables and secrets, Objectives, the telemetry reference, Daemon settings and health, and a page for the Windows plugin.
- Docs site: a light design from the colours of the web UI, mermaid diagrams drawn on the site, a new mark and an SVG favicon.
- Docs: the diagrams are drawn from their sources as SVG (`scripts/render-diagrams.mjs`, tools pinned in `scripts/diagrams/`), and a new diagram shows how a run executes.
- Docs: one command takes every Kronika screenshot from a seeded stack (`scripts/docs-shots/shoot.sh`); 38 current pictures replace the dark 2.x ones.
- Windows: the native function `network_blackhole_rollback` deletes the firewall rule of `network_blackhole`. It takes the same `port` or `remote_host`. A rule that is not there counts as removed, so it can run twice, and an experiment can now declare the rollback.
- CI: every pull request that touches the docs builds the site with the Pages builder, checks it and shoots it at desktop and phone width (`Site preview`), and checks that each diagram is what its source draws.
- CI: the docs are checked against the code. The CLI reference must name every flag, default and subcommand of `--help`; the Kronika pages reference must list the API calls each page makes and the run colours of `web/src/lib/tone.ts`; every in-page link must land on a heading; every repository path a page names must exist; every image a page names must exist, and every image must be named by a page.
- CI: a prose check fails a pull request that adds an em or en dash or a Title Case heading to the docs, and a pull request body needs the headings Why, What changed, Scope, Tradeoffs, Blast Radius and Verification in at most 40 lines.

### Changed

- GameDay: `tumult gameday run` and `tumult gameday analyze`, and the MCP tool `tumult_gameday_run`, print "GameDay score" where they printed "Resilience Score". The resilience score is another score, on the Resilience page. Field names do not change.
- Agentic: the error of the score gate says "agentic score gate failed", not "resilience score gate failed".
- CLI: the help of `tumult gate` says it asks for a verdict on the compliance score of a target.
- CLI: `tumult init` and the MCP tool `tumult_create_experiment` write one `starter` template, which `tumult new --from starter` also gives. With `--plugin`, the first step of the method reads the first probe of that script plugin, and a plugin that is not installed is refused. The plugin only went into an `echo` before. A native plugin gets the plain starter.
- Journals: a step stored as `timeout` reads as `failed`. No run wrote that status. The MCP output schema of a step lists `succeeded`, `failed` and `skipped`.
- Web: the charts of Overview, Logs, Metrics, Traces, Scores, Resilience, Performance and the forecast follow the theme button, also on a direct load in the light theme.
- Docs: the sidebar follows tasks (Get started, Concepts, Guides in four groups, Reference, Plugins, Operate, Releases, Blog). Guides are short, with a picture for each idea; pages that covered one topic are merged, and their old addresses redirect. The test protocol and the other contributor pages leave the site; `CONTRIBUTING.md` says how we test.
- Docs: claims that did not match the code are fixed against it, for example the action count (92), the ChaosGraph node kinds and relations, the capture policy of agentic spans, the default of `KRONIKA_LAKE_INTERVAL` (24h), the org file path of the DORA score and the flags of every command.
- Docs: the security assessment describes 3.0.3 and names what it did not assess, and `SECURITY.md` supports the latest 3.0.x only.
- CI: `Mutation tests` is one check that every pull request reports, and it must pass before a merge to `main`. A pull request that changes no Rust skips the sixteen parts, and a part may run for 350 minutes. `Demo crates` is a required check too.
- CI: `cargo deny` replaces `cargo audit`, every crate reads the workspace lints, the Documentation check runs on pull requests with rustdoc warnings as errors, and `make precommit` runs what CI runs, plus the mutation tests of the changed lines.
- CI: Coverage fits the runner disk (the llvm engine of tarpaulin, debug info stripped at link), and cargo-tarpaulin, cargo-nextest and cross are pinned.
- Workspace: the spawn lock lives in the new crate `tumult-spawn`, so every crate that starts a child can take it. `tumult_core::spawn::alone` still works.

### Deprecated

- ClickHouse as the store of `tumult run`. When `TUMULT_CLICKHOUSE_URL` is set, a run logs the warning `cli.clickhouse.deprecated`. Tumult 3.1 removes ClickHouse.

### Removed

- The `tumult-baseline` crate and the statistical baselines guide. No run used them. `--baseline-mode skip` still works and runs as `full`. The `baseline:` block of an experiment stays valid.
- `SshPool` and `SshSession::upload_file` in `tumult-ssh`, with the `UploadFailed` and `InvalidPath` errors. No step used them.
- The agentic evidence record in `tumult-otel` (`TelemetryEvidence`, `PayloadMetadata`, `AgenticTraceContext`, `GenAiOperation`). No run sent it.
- The baseline panels of the SigNoz dashboard `tumult-plugins-baseline`. No code sends those metrics.
- Journals and reports: the fields `degradation_onset_s`, `degradation_peak_s`, `degradation_magnitude`, `graceful_degradation`, `residual_degradation`, `data_integrity_verified` and `data_loss_detected`, and their rows in the HTML report. They were always empty. A journal that still has them reads as before.
- API: the `sources` block of `GET /api/starmap`. It was the same in every answer.
- Rust API: `TumultPlugin`, `PluginOutput`, `ActionOutput`, `ProbeOutput`, `PluginRegistry::register_native`, `has_action` and `has_probe`, `executor::execute_script` (use `execute_script_until`), `tumult_forecast::steady`, `tumult_perf::percentiles`, `Percentiles` and `bootstrap_difference`, `tumult_core::execution::ExecutionError`, `all_succeeded` and `count_by_type`, and `RunConfig::max_concurrent_faults` (the `max_concurrent_faults` of the experiment still caps faults).
- Web: the client calls `scores`, `timeseries`, `forecast`, `manualAttach` and `manualImport`, which had no caller.
- Scripts: `scripts/aqe-mcp-client.mjs`, `scripts/demo-mcp-http.sh`, `scripts/ui-authoring-check.sh` and `scripts/proof/structured-logging/proof.sh`. Nothing ran them.

### Fixed

- Runs: on macOS a probe, a process step, a script plugin step, the network proxy or an agent CLI no longer waits until its timeout, or until an unrelated load window ends, when another child starts at the same moment. A child started between the two steps of a macOS pipe kept the pipe open. Every child with piped output now starts one at a time.
- Images: the CLI and MCP images run tini as PID 1, so a process an experiment leaves behind is reaped. The systemd unit of the MCP server runs `tumult mcp serve` from the `tumult` binary of the release archive.
- Agentic: `tumult agentic proxy` no longer prints an `HTTPS_PROXY` hint for Copilot. The proxy is a base URL and opens no tunnel.
- SigNoz: `scripts/signoz-bulk-import.sh` imports the spans snapshot that `_meta.json` of the lake export names, and only once. It looked for a path the export never writes. `PARQUET_GLOB` is refused.
- Deploy: the systemd unit of tumultd gives the default of `KRONIKA_LAKE_INTERVAL` as 24h, and the MCP unit is described as the MCP server.
- Examples: the process kill example starts its target in the method, and its steady-state probe only reads. The probe started a `sleep 300` itself, so a sample taken while the method ran could start a new target after the kill, and the run deviated. The check that the target is gone waits up to five seconds for the kill to take effect.
- Kronika demo: `batch-worker-pool` no longer races its sampler. Its hypothesis probe removed the `done-*` files, so a sample between the batch and the count emptied the count. A `batch-scratch` control clears the files before and after the run, and the probe only reads.
- Examples: the Pumba stress steps of `api-saturation`, `pg-cpu-stress` and `pg-mem-stress` use the stress-ng of the lab SSH image, `tumult-sshd:lab`. The default stress-ng image of Pumba picks its code by CPU model, and it stopped with SIGILL on a runner where AVX-512 could not run. The lab experiments run Pumba 1.6.0 pinned by digest.
- Plugins: the `tumult-pumba` actions run Pumba 1.6.0 pinned by digest. `stress-container` names its stress-ng image (`TUMULT_STRESS_IMAGE`, default `ghcr.io/alexei-led/stress-ng:0.20.01` pinned by digest) and gives Pumba its stressors as one argument. The shell split them into words, so Pumba got only the first word.
- Docs: 35 broken links in the code docs.
- Docs: the date of 3.0.2 is 2026-11-20.
- Tests: flaky tests are fixed at their cause: a truncating write in a lab, a pid file written too late, two samples that counted reads of the old state, daemon tests that picked a port and bound it later, and game day lab steps that started outside the spawn lock.

### Security

- `url` 2.5.9 for RUSTSEC-2026-0592 (a stack overflow in `Url::origin()` on nested `blob:` URLs), in the workspace, the demo apps and the fuzz crate.

## [3.0.2] - 2026-11-20

This release goes through experiments from end to end. It fixes the
experiment files, the tests of the runs, the evidence a run leaves, the
output of a run, the reports and the roll-up into scores. There is no
schema change, and the lake stays on v21. Some runs and numbers come out
differently on purpose, so read the
[3.0.2 release notes](docs/releases/3.0.2.md) before you upgrade.

### Changed

- Experiments: a key the format does not know on a step, a provider or a tolerance is an error that names the key. It was dropped without a word, so a step with `execution_target:` ran on the local host.
- Experiments: a key written twice in one object is an error that gives both line numbers. The decoder kept the last one in silence.
- Experiments: validation refuses a timeout, a pause or the duration of a flat load that is not a number of seconds from 0 up to 2^64, in the method, background steps, rollbacks, hypothesis probes, guards and controls. A negative `timeout_s` on a script step made the executor panic, and a negative pause was skipped.
- Experiments: validation refuses an objective on a metric outside the catalogue, and a `probe.<name>` metric must name a probe of the steady-state hypothesis. Such an objective could only end inconclusive.
- Experiments: validation refuses a load tool without an adapter (jmeter) and an oha threshold name the adapter does not check, and the daemon refuses them when it takes a run. Such a load passed and then failed or deviated in the run. A k6 load with thresholds stays valid and logs `load.thresholds.not_applied`.
- CLI: `tumult validate` refuses a step, a guard or a control that names a plugin, a function or an action this binary does not have, and lists what is there. It only warned, and the step failed when the run reached it.
- Runs: a probe with a tolerance is judged wherever it runs. A probe in the method that reads a value outside its tolerance is a failed step, the run is deviated, the rollbacks run and recovery is measured. Only the probes of the steady state were compared before. A probe in the rollbacks that does not hold makes the rollback fail.
- Runs: a probe in the method that could not run makes the run deviated, not failed, and the run keeps its recovery time. An action that fails still makes the run failed.
- Runs: a run whose method action failed reports no time to recovery. Its `rto` and recovery objectives are inconclusive, and a GameDay counts it as not recovered within target. It reported 0 s and `met`.
- Runs: a guard halt, Ctrl-C or a stop over the API ends the step that is running. A process or script step is killed with its process group and recorded as failed with "stopped before it finished". The run waited for the step. A native step, the rollbacks, the guards and the hypothesis checks run to their end.
- Runs: the status of a run has one spelling, in lower case, in the journal, the root span, the `experiment.completed` log, the API and the evidence pack. That log is written once for each run, also for an aborted, interrupted or halted run. Runs stored before 3.0.2 are read in either spelling.
- Runs: `tumult.probes.total` counts a probe as passed, outside tolerance or plugin failed, and only a failed plugin adds to `tumult.plugin.errors.total`. A probe that read the wrong value counted as a success, and a probe of a target that was down counted as a plugin error.
- Runs: a sample of a hypothesis probe outside its tolerance has an error span, as the journal says. The error counts of `/api/traces` and `/api/topology` grow by the number of failed samples.
- Load: the daemon runs a load with the tool that `load.tool` names. It always ran k6. A tool without an adapter is an error before any step runs.
- Load: the error rate of a k6 HTTP script is failed requests over requests, and its request count is `http_reqs`. Both came from the checks and the iterations of the script, so a script without a check read 0. A script that sends no HTTP request keeps its checks and iterations.
- GameDay: a game day whose shared load does not start ends with the error before any experiment runs. It went on without load and scored load impact 1.0. A declared load that left no result scores 0.0.
- GameDay: an experiment inside a game day that declares its own load runs that load with its own tool. It stopped the campaign.
- CLI: `tumult gameday run` exits with 1 unless the game day is COMPLIANT, after it writes the journal. It exited with 0 for each game day that wrote a journal.
- CLI, MCP: `tumult gameday run`, `tumult_run_experiment` and `tumult_gameday_run` refuse a journal that is already at their path before anything runs, as `tumult run` does. Pass `--force` or `force: true` to replace it. The MCP tools replaced it and the CLI game day wrote over it after the whole run. An MCP run to the default `journal.toon` fails the second time.
- CLI: `tumult run` reads and validates the experiment before it refuses an existing journal, so an experiment error comes first.
- Demo: the control panel, `demo/proof/validate.py` and the MCP demo scripts pass `force: true`, so a domain can run again and replaces its journal.
- CLI, MCP: `tumult gameday create` and `tumult_gameday_create` refuse a load tool without a script, a script or a VU count without a tool, and jmeter. `tumult gameday create` keeps an existing game day file and fails. `--load k6` without `--load-script` wrote a file that `tumult gameday run` could not parse.
- CLI: `tumult run --dry-run` and `--output-format` cannot be used together.
- Reports: the JUnit report has a case for each check of the steady state, named after the hypothesis, that fails when the check did not hold. A deviated run had no failing case, so a CI job that read the file stayed green.
- Reports: the journal hash in the HTML report is the SHA-256 of the journal file, so `sha256sum` gives the same value. It was a 64-bit hash of the standard library hasher that no other tool could check.
- Reports: the HTML report has no "Resilience Score" row. The value was 1 for a completed run and 0 otherwise, which the status says.
- Reports: the executive digest says "compliance score" where it said "resilience" and prints a line that says what the score measures. A stored digest keeps its old text.
- Reports: a bar in a report chart has one colour. A bar took its colour from its place in the list, so a score of 100 could be drawn in the red of a failure.
- Reports: the run report spells the outcome as the journal does ("halted", not "Halted").
- Metrics: `action_duration_p95` is the 0.95 quantile. It was a mean.
- Scores: a completed run passes, a deviated, failed or halted run fails, and an aborted or interrupted run is no evidence. The scorecard, the Star Map, DORA and the issue counts of the digest leave a run that is no evidence out, and the latest run that proves something decides the score of an experiment. The views did not agree on a halted, an aborted or an interrupted run.
- Scores: a scorecard with nothing on record has no score. `/api/scores` returns `portfolio: null` and the band `unknown`, where it said 0.0 and `poor`. A node of the organisation tree with nothing scored is `score: null` and `unknown` in `/api/scores/tree` and sorts after the scored nodes, and the Scores page shows a dash.
- Scores: the change of a score is null when there was no score at the start of the period, in the digest, `/api/scores` and `/api/scores/tree`. A first score read as a rise from 0. The score trend has no point before the first run.
- Scores: a manual exercise has one discipline in each view, the one the house parameters (`manual_kinds`) give it. With the default parameters a pentest or a TLPT counts as security, and a tabletop or a record of type `other` counts towards no discipline. The risk view counted them as chaos. A service that others call and that has only such a record is an untested dependency, and that finding says no test targets it.
- Scores: the mean time to recover on the home card, its sparkline, the executive digest and the metric `mttr` is the mean over runs (`run_roots`). A run stored only as a journal counts, and a span that is not the root of a run does not. With no run that reports a recovery time there is no value. A house with its own copy of `metrics/mttr.yaml` keeps the old number until it takes the new file.
- CLI, MCP: the recovery line of the compliance summary is the share of the runs that watched for recovery whose target came back within target, with the number of runs. It counted only the runs that did recover, and used the mean resilience score when none had a time. When no run watched, the line says so and the verdict rests on the pass rate alone.
- CLI, MCP: `tumult trend --target` and `tumult_trend` match the target the journal names, not a part of the title. A journal without a target is left out and counted. The summary line covers the same runs as the points.
- Web: the home card "Hypothesis pass rate" is "Run pass rate". It is the runs that passed over the runs that passed or failed, counted from runs, and it no longer sums the counter `tumult.experiments.total`. The table of targets and the Ask answer use the same rate. The API field `pass_rate` keeps its name.
- Web: the two scores have one name each, Compliance score and Resilience score. The Resilience page, the Scores page and the Star Map drawer show one line for each that says what it measures.
- Web, Reports, TUI: the colour of how a run ended follows its verdict. Deviated and halted are red (deviated was orange, halted grey or without colour). Aborted and interrupted are grey (they were red in the web and the CLI run report). The manual outcome `partial` is a warning in lists.
- Web: the pie of the home page is "Fault injections" and counts fault injection steps only, without probe samples or steps of a rollback. It was "Fault breakdown". "Experiments per day" is "Runs per day". A manual record typed "observation" is no longer in the pie.
- Web: the GameDay page has an Environment field, and the launch waits until it has a value. Each campaign of the page ran in "dev". An API request without `env` still runs in "dev".
- Web: the blast radius panel of a run page is headed "Planned blast radius" and says it is a plan.
- TUI: the column "Resil" is "Hypothesis met" and shows yes, no or a dash. A run whose step failed while the target held reads yes. The sort and the trend follow.
- API: the outcome filter takes the six endings and `incomplete`, in any case. Aborted, interrupted and halted runs are no longer `incomplete`.
- API: a store write that fails on the OTLP endpoints answers gRPC `UNAVAILABLE` and HTTP 503, so the exporter sends the batch again. It answered `INTERNAL` and 500, which an exporter does not retry.
- MCP: `tumult_coverage` reports a store it cannot read as an error. It reported zero coverage.
- Autopilot: a playbook with a rollback and no guard is downgraded on `guard.present`. It was proposed with "no rollback declared".
- Autopilot: a steady-state hypothesis without a probe is no steady state for the daemon approval gate and the API recommend path, as it was for MCP. The answer of `POST /api/risks/{id}/recommend` gains `candidate.playbook_error`.
- Store: a catalog action counts as tested when a stored run's definition calls that function of that plugin. Step names were compared with function names, so a step named like a function of another plugin closed that gap. A journal ingested without its definition closes no coverage gap. Gaps stored by an earlier `--refresh` stay until the next `tumult chaosgraph coverage-gaps --refresh`.

### Fixed

- Daemon image: a process that an experiment of the daemon leaves behind is reaped when it ends. `tumultd` was PID 1 of the container and reaped nothing, so a killed worker stayed a zombie, `kill -0` still found it, and the `worker-process-kill` step of the seeded game day deviated. The image runs `tini` as PID 1 now, and the image smoke test checks that orphans are reaped.
- Examples: the k6 smoke script sends requests to the demo app, and the load examples aim at `/checkout/1`, a route the demo app serves. They aimed at `/api/checkout`.
- Examples: the saturation and ramp examples put their fault on the demo stack, and the saturation run stops the stress it started. Its probe had a second `tolerance` block, and that one was in force.
- Examples: `redis-chaos` pauses Redis and reads the key back afterwards, and `cpu-stress` measures how long a new process takes to start. The first injected nothing and the second could not fail.
- Examples: the Q2 GameDay drives its load with the PostgreSQL script, and its CPU and memory stress steps have a 30 second timeout. With 10 seconds both steps timed out on a busy CI runner.
- Examples: the shipped experiments name their kind, their target and their environment, and a test fails when a shipped file leaves one out. 34 files named neither, so their runs counted as chaos against no system.
- Examples: the four examples that change the host carry the tag `host-changing`, and their description starts with what they change. The DNS example resolves the name after the redirect and undoes the change with the rollback of the plugin.
- Examples: the process kill example matches a command line that is exactly `sleep 300`. It ended its own shell.
- Examples: `net-chaos`, `dns-redirect-chaos` and the demo experiment `demo-net` remove their fault as the last step of the method. A run that completes runs no rollback, so the proxy or the hosts line stayed after the run. A test holds each shipped experiment to this.
- Examples: the AWS FIS example names its template in its status, stop and rollback steps. It stopped a made-up id.
- Examples: `examples/agentic/fake-http-malformed-json.toon` is removed. It was no experiment and failed `tumult validate`.
- Experiments: the environment of a process provider takes a number or true/false as text, so `WORKERS: 4` needs no quotes.
- Lab: the SSH server of the lab becomes healthy. Its health check used `ssh-keyscan`, which is not in the image, so `docker compose up --wait` failed.
- Demo: `scripts/demo-topology.sh` writes its runs to its own store (`TUMULT_LAKE_PATH`) with a journal per run, and each check can fail the script. The runs went to the lake of the user, and a failing check printed nothing.
- CLI: `tumult validate` and the dry run say that a `baseline:` block is declared and that a run does not use it. They printed `Baseline: configured (Phase 1)`.
- CLI, MCP: the help of `tumult run`, the MCP tool `tumult_run_experiment` and the MCP server describe an experiment or resilience experiments, not a chaos experiment.
- CLI: `tumult run --output-format json` writes the journal and nothing else to stdout, also for a run that did not complete. The lines for a person go to stderr. Text came first, and a run that did not complete printed no JSON.
- CLI: the dry run writes one of a thing in the singular ("1 step", not "1 steps").
- CLI: `tumult run --load` replaces the load of the file before validation, so the load that is checked is the load that runs.
- CLI: `tumult run --load none` runs the experiment without the load of its file. It did the same as no flag.
- Runs: the root span of a run carries its status, whether the hypothesis was met, the recovery time and the blast radius, and its span status is Ok only for a completed run. The game-day report showed no verdict, recovery time or blast radius for a real run, and the MTTR number stayed empty.
- Runs: a probe that panics in a sample or in a hypothesis check is a failed probe, and the run goes on to its rollbacks and its journal. A panic left the runner with no journal and no rollback.
- Runs: a guard probe that panics counts as a breach and halts the run. The guard thread died and the run went on without a guard.
- Runs: the probes in `during_result`, `post_result` and `probe_samples` keep the order of the experiment file. The order changed from run to run.
- Runs: an experiment whose load did not start ends as failed, tells the controls, writes its outcome on the root span and logs `experiment.completed`. It skipped the end of the run.
- Runs: a stop that comes after the runner returned keeps the status, the end time and the duration the run logged, and still runs the rollbacks the run did not run. It rewrote the stored journal to interrupted.
- Load: k6 reports the 99th percentile. Each k6 result had `latency_p99_ms` 0.
- Load: the count of failed checks in the text summary of k6 1.x is read right.
- Load: an oha load window is stamped with its start, as the lake, the charts and the report read it. Each point sat one window late. The recorded journals under `examples/recorded/` keep the old stamps until they are recorded again.
- Load: recovery of a stored run runs the rollbacks and leaves the load out, so a load that can no longer run does not block the cleanup.
- GameDay: a game day that ran each experiment waits for its shared load to end, and a cancelled or error-stopped game day aborts the load and keeps what was measured. A game day stopped its load too early and lost the k6 result, and a cancelled one waited for the whole plan.
- Store: a run stored only as a journal shows in Experiments, the scorecard, the Star Map, the charts and the Overview counts, marked "journal only". It also counts in the issue counts of the digest, the DORA evidence and the Ask answer "how many experiments ran". A plain `tumult run` sends no trace, so its run was in the lake and nowhere on screen.
- Store: `tumult store purge` removes the whole run in one transaction, with its load results, probe samples, NFR verdicts, graph edges and its own graph nodes. A purge that fails part way removes nothing. It left those rows, and the Star Map went on counting a purged run.
- Store: the Parquet data archive holds the probe samples, the objective verdicts, the performance verdicts, the forecasts, the accepted risks, the function register with its daily history and the entity and service version history. A store filled from the archive could show a verdict without the numbers behind it.
- Web: the Runs list and the header of a run show one run time, ended minus started, and a new Waited value, started minus queued. The list showed ended minus queued, so a run that waited for an approval looked hours long.
- Web: the metric points of an experiment page are those of that run, in the time of the run plus one export interval. The page showed the points of each run of the experiment.
- Web: the page of a run that waits for approval shows the approvals so far ("0/2"). It showed "/2".
- Web: the GameDay page finds its campaign however many runs came after it, and follows a new campaign at once. A launch the server refuses says "Not allowed to run in" with the environment.
- Web: the run page shows the planned blast radius of a run started with vars, and the approvals detail prints the parameters as JSON. It printed "[object Object]".
- Web: the Objectives heatmap of the Resilience page colours a cell by its margin and writes the objective ids at a slant. It coloured a cell by its place in the list and skipped ids.
- Web: the compliance trend of the Resilience page places a point by its instant. With a missing instant, points sat in the future.
- API: JSON numbers read from the lake are parsed exactly, so a number no longer differs in its last digit from the one a journal stored.
- API: the metric explorer finds a metric that has data, and `GET /api/metrics/catalog` lists each metric name the reader may see. Both read a sample of 5000 rows per table, so a metric with data could answer 404.
- API: `POST /api/risks/{id}/recommend` writes `kind:` and `target:` once in the definition it scaffolds, and a kind that does not exist is an error that names it.
- Scores: `/api/scores` and `/api/scores/tree` of a reader scoped to environments hold the runs and manual records of those environments only, and the portfolio score is the one `/api/gate` judges for that scope. A name that ran in staging and in prod showed the prod row to a staging reader.
- Scores: a run that logged its end twice is listed and counted once, with the status of the later log.
- Scores: Ask lists only failed runs under "which experiments failed".
- Scores: the sparkline of the deviation card divides by the traced runs, as its value does.
- Reports: the score trend of the executive digest has dates on its x axis, named "Date (UTC)", and a y axis named "Portfolio score". The x axis had no label.
- Reports: the weekly metric digest names its period, shows each value in its unit with the change against the period before and a sparkline, and draws a bar chart for a metric with a dimension. It printed raw numbers, a duration in nanoseconds and a chart reference that nothing drew.
- Reports: a digest of an empty store says that no experiments are on record, a target at the full score is not named as the weakest, and the card "Experiments tested" counts a run that sent no trace.
- Reports: the run report of one run of a game day shows the spans and logs of that run. A game day runs in one trace, and the report showed the other runs too.
- Reports: the run report reads up to 20,000 spans and warns when a run has more. It read the first 500 without a word.
- Reports: the run report folds a warning or an error that a run logged many times into one line with "(× n)", and says when it shows only the first 100 different lines. A warning logged 150 times hid the error after it.
- Reports: the run report finds the rollback by the span `resilience.rollback`, and says "not known" when it left spans out and read no rollback span. A database `ROLLBACK` span counted as the rollback.
- Reports: the HTML report shows "at least X" as the recovery time of a probe that did not come back. It showed the time to the last failing sample as a recovery.
- Reports: the evidence pack lists a verified manual `partial` as an open weakness, as the digest does. The digest prints "not recorded" for a record without a severity, where it printed "medium".
- Reports: counts read as words ("1 was later fixed", "2 open weaknesses").
- MCP: a viewer can no longer read host files through `tumult_analyze` and `tumult_analyze_store`. The store turns off external access before the query runs, so DuckDB refuses host files, `COPY`, `ATTACH`, `INSTALL` and `LOAD`.
- MCP: `tumult_discover` lists `tumult-windows`. Discovery read its own copy of the native plugin list.
- Autopilot: an approved broken-control decision runs its playbook when the gate now answers enact. The re-gate vetoed it for the break it was recorded to revalidate.
- Autopilot: a playbook that cannot be read is vetoed with "playbook unreadable" and the error. The veto said the experiment had no steady state and no fault. A `validator.not_hollow` veto and a line of `tumult autopilot status` show the reasons, and the change-event loop logs `mcp.autopilot.playbook.skipped` for a playbook it skips.
- Plugins: the Kafka probes `consumer-lag`, `under-replicated` and `broker-count`, the timewarp probe `clock-offset` and the Redis probe `redis-info` fail when their query fails. They printed 0, so a cluster that could not be reached passed a check for zero lag.
- Plugins: `under-replicated` and `broker-count` print one number, and `broker-count` counts each broker. A healthy cluster printed two zeros, and three brokers read 1.
- Plugins: the MySQL and Postgres actions `kill-connections` count the connections they ended. They counted each `KILL`, also one that failed, and each line with a t in it.
- Plugins: a second `start_proxy` on a listen address that already has a chaos proxy is refused and names the running pid. It replaced the pidfile of the first proxy, which no stop could find again. `tumult-net-proxyd` writes its pidfile after it binds.
- Plugins: a script plugin gets `TRACEPARENT` and `TRACESTATE` of the span that runs it, so a script can add spans to the trace of the run. The keys were set in lower case, and no script read them.
- Plugins: the `add-latency` action of the network plugin works without `TUMULT_TARGET_IP` and then delays the whole interface. The script stopped before any `tc` call.
- Plugins: the `ping-latency` probe fails with the message of `ping` when the host does not answer or `ping` prints no round-trip line, and on macOS the `cpu-utilization` probe fails when `top` fails. Both printed nothing and ended with 0, so a probe with no tolerance passed for a host that was down.
- CI: the examples proof runs what `examples/expectations.json` and `gamedays/expectations.json` name and compares each journal with its entry. It also starts on pull requests that touch an example, a GameDay, a proof script or the lab. A recorded journal is removed before its run, so the gate reads only journals of this run. It ran eight examples and passed when each journal said completed.
- CI: the coverage workflow no longer names a crate outside the workspace.
- Demo: `make demo-check` compares the journal of each demo run and of the Krönika seed with its expectations file, and runs the guard halt and the two topology experiments. It runs the first experiment once more in the same stack, which a fault that stays in place fails. It passed when each run printed a status line.
- Demo: the Grafana dashboard reads `tumult_experiments_total` and `tumult_action_duration_seconds_bucket`, the names the platform exports, and the SigNoz dashboard import aims at port 3301, where the compose file publishes SigNoz.
- CI: `.cargo/audit.toml` no longer ignores RUSTSEC-2023-0071. The `rsa` crate left the lock file, so the ignore covered nothing.

### Added

- CLI: `tumult run` ends with a line on the hypothesis before and after, a line with the objectives met, breached and inconclusive (and one line for each that was not met), and a line on the load. The `Status:` line keeps its wording. `tumult gameday run` prints the same load line.
- CLI: `tumult run` prints the SHA-256 of the journal it writes.
- CLI: `tumult run --dry-run` shows the kind, the target, the recovery targets, the objectives, the load and the guards, and runs nothing.
- CLI: `tumult export` to Parquet, CSV or Arrow also writes the steps of the run, one row per step, in `activities/<journal>.<ext>`. A JSON export is unchanged.
- Reports: the HTML report of `tumult report` shows the whole journal, with sections for the halt, the steady state, the rollbacks, the objectives, the load, the measurements during and after the fault, the versions, the blast radius, the estimate, the analysis and the regulatory mapping. A section is only written when the journal holds its part. The page follows the light or dark setting of the browser.
- Reports: the HTML report draws up to five charts without a network (a timeline of the steps, the headroom of each objective, load latency, throughput with error rate, and the probe samples), with the time of the fault shaded. The report stays one file, and a report without a chart has no script.
- Reports: `SOURCE_DATE_EPOCH` sets the time the HTML report says it was generated, so one journal gives one file.
- Web, API: the page of an experiment run shows the evidence of its journal in the panels Steady state, Objectives, Steps, Load and Probe samples, with charts of the load and of the samples. `GET /api/experiments/{id}` gains `evidence`, which is null for a run without a journal.
- Web, API: `/api/experiments` rows and `/api/scores` experiments carry `journal_only`, and the Experiments list, the run page and the Star Map drawer mark such a run.
- Web: a legend under the per-day chart, the calendar, the coverage and objectives heatmaps of the Resilience page and the three DORA charts, and axis names with their scale.
- TUI: HALTED and INTERRUPTED pills and filter entries, and TIMEOUT and SKIPPED for a step.
- API: `GET /api/runs` takes `registry_id`, the runs of one definition.
- API: `/api/metrics` and `/api/timeseries` give the unit of a metric, and the shipped metric definitions say their unit.
- Runs: a step span carries the name of its plugin as `resilience.plugin.name`.
- Plugins: the AWS FIS and EC2 steps read `AWS_ENDPOINT_URL_FIS` and `AWS_ENDPOINT_URL_EC2`, so a VPC interface endpoint can be used. Without them nothing changes.
- Plugins: a FIS stop or status can name `experiment_template_id` in place of `experiment_id`. A stop by template stops each pending, initiating or running experiment of the template, and a status by template is the status of the newest one. The role needs `fis:ListExperiments` for it.
- CI: a job "Demo crates" runs `make demo-test`, which runs fmt, clippy and the tests of the three demo crates. `make precommit` runs it too, and Dependabot reads the lock files of the demo crates.
- CI: the SQL lint also reads the SQL that functions build, from a kept file that a test holds to the code, and it reads the v5 migration it missed.
- CI: `cargo deny` passes over the two new notices that chrono and humantime are unmaintained (RUSTSEC-2026-0543 and RUSTSEC-2026-0542). Neither names a vulnerability and neither has a fixed release. `deny.toml` gives the reason and a review date.
- CI: the Test job installs cargo-machete 0.9.2 and the deny job cargo-deny 0.21.0. The releases 0.10.1 and 0.22.0 do not build on Rust 1.92, the toolchain of the workspace.
- CI: the examples proof installs the apt key of k6 as a plain keyring, taken from dl.k6.io and pinned by the fingerprint of its primary key. apt no longer read the keybox that `gpg --keyring` wrote, so the k6 install failed.
- CI: the mutation tests pass. A game day computes the time its load has left as a duration that stops at zero, so no change to the sum can make it wait for hours. Three kinds of change no Linux test can see are excluded, each with its reason: one that gives the same text for every input, two that insert no rows where none were inserted, and the twins of a function that Linux does not compile. A test pins the padding of a wide range in the trend chart of the compliance report, which no test read. The mutation workflow runs in 16 parts, because with 8 a part ran past its time limit.
- Docs: the guides, the reference pages (Kronika pages, architecture, test protocol, metadata standard, regulatory mapping), the plugin pages, the demo and docker pages and the READMEs of the crates follow the changes above, and each was checked against the code. The plugin docs no longer show keys the format does not know.

### Quality

- Tests load each shipped experiment and each experiment block in the docs. Each experiment set has an expectations file that the proof gates compare journals with. Each report is compared with a kept file. Mutation tests run on the changed lines (`make mutants` and a workflow), and a behaviour a user can see has at least one test through the binary, the real executor or a store written by the code that writes it in production. The recording of five real runs that the tests of the readers, the reports and the charts use was made again with this release.

## [3.0.1] - 2026-11-16

A patch release: the product is named the same way everywhere, a few
web UI fixes, and the open dependency updates. No schema change and no
upgrade steps from 3.0.0. See the
[3.0.1 release notes](docs/releases/3.0.1.md).

### Fixed

- `tumult --help`, `tumultd --help`, the footer of the HTML report, the MCP server title and instructions, and two model prompts described a chaos engineering platform. They now say resilience intelligence platform, like the README and the website. The workspace description and keywords follow. Commands, API paths and file formats are unchanged.
- Web: the line under the product name (sidebar, login page, page title) reads "resilience intelligence".
- Web: the experiments list and the experiment page showed two different durations for one run (root span against journal). Both now show the journal duration, and so does the run list in the Star Map drawer; the experiment page shows the longer trace span next to it with its own label.
- Web: the time axis of the Logs volume chart ran past the current time with wide buckets. It now ends at now, and a bucket outside the window (the clocks of browser and server differ) widens the axis instead of being lost.
- Web: names of runs that start close together were drawn over each other on the Metrics chart. A name is hidden when it would touch the last shown one; the line and the hover text stay. A name at the edge of the chart is anchored to its line, so the border no longer cuts it off. The time axis of that chart now shows the selected range up to now; with a single bucket it used to run days into the future.
- Docs: the README and the landing page of the website link to the release notes, the website has a Releases section, and the 3.0.0 changelog entry marks its two breaking changes (delta metrics by default, `tumult perf` inconclusive verdict) as breaking.

### Changed

- Dependencies: argon2 0.6.0 (off the release candidate), hmac 0.13 with sha2 0.11 in the Tumult crates, crossterm 0.29 for the terminal UI, http-body-util 0.1.5. Password hashes, SigV4 and webhook signatures, backup checksums, execution fingerprints and preview tokens keep their format; known-vector tests pin them. Third-party crates still bring sha2 0.10 and crossterm 0.28 into the lock file.
- CI: actions/checkout 7.0.1, Swatinem/rust-cache 2.9.2, dependabot/fetch-metadata 3.1.0, all pinned by commit SHA.

## [3.0.0] - 2026-11-16

Tumult moves from chaos testing to resilience intelligence. Runs of every
test kind, live telemetry and recorded exercises become evidence for a
resilience score, ranked risks, a DORA and ICT maturity score, performance
verdicts, forecasts and the Star Map in the Krönika web UI. Read the
[3.0.0 release notes](docs/releases/3.0.0.md) first: the lake schema
moves to v21 and cannot be opened by an older binary.

### Added

- Experiment definitions can name their system under test (`target`: system, technology, environment, criticality), emitted as `resilience.target.*` on the root span so CLI runs score, scope and gate by target like daemon runs do.
- Experiment definitions carry a test kind (`kind`: chaos, performance, robustness, dr, security; `kind: load` is recorded as performance), non-functional objectives (`nfr`, verified by a run of any kind) and recovery targets (`rto_target_s`, `rpo_target_s`). Coverage and scores count four disciplines: chaos, load / performance, robustness (a `dr` run is part of it) and security. Every objective gets a `met` / `breached` / `inconclusive` verdict from the run's measurements; a breached blocking objective turns a completed run into a deviation. `kind: dr` requires `rto_target_s`, measured against post-phase MTTR. The root span carries `resilience.test.kind`.
- Raw probe samples from the during and post phases are kept in the journal (`probe_samples`) and in the lake (`probe_samples` table), alongside `nfr_verdicts` and the new `experiments.test_kind` / RTO / RPO columns (schema v16, additive). Parquet backups from before v16 still import.
- CI gate: `GET /api/gate/{target}` returns the target's score as a `pass` / `warn` / `fail` verdict with reasons and evidence, honouring environment scopes; `tumult gate <target>` turns it into an exit code. Pipeline templates in `deploy/ci/`.
- Passive risk scan: `GET /api/risks` ranks findings from the evidence already in the lake (failed latest runs, disciplines with no or stale evidence, breached objectives, missed recovery targets, dependencies nothing has tested, definitions that never ran) and from the Kubernetes manifests under `KRONIKA_MANIFESTS_DIR` (single replica, no resource limits, no readiness probe, no disruption budget), with a coverage matrix of targets against the four disciplines (chaos, load / performance, robustness with disaster recovery, security). `POST /api/risks/{id}/suppress` accepts a finding for a while; rows are hash-chained per finding in the new `risk_suppressions` table (schema v17) and expire on their own.
- Continuous posture score: `GET /api/posture` combines objective margins, discipline coverage, evidence freshness and recovery against target per target, criticality weighted, next to the risk summary and the top findings. The Gremlin-compatible compliance score is unchanged.
- OpenTelemetry contract: `resilience.target.*` carried as resource attributes (how an auto-instrumented application declares its target once, at deploy time) now promote to the lake's target columns, and the semconv `deployment.environment(.name)` stands in for the target environment. `GET /api/otel/conformance` reports per service which contract attributes every span carried, the level (`none`, `target`, `spine`) and what is missing. A guide (`docs/guides/otel-autoinstrumentation.md`) and `examples/otel/` show auto-instrumentation for Java, Python, Node.js, .NET and Kubernetes with the naming standard, and a Collector pipeline that enforces it.
- Risk to experiment to autopilot: `POST /api/risks/{id}/recommend` turns a finding into a registered experiment (scaffolded from the live fault catalog with the discipline and target attached, or the experiment the finding is about) and an autopilot candidate with a `risk` trigger; when a policy is loaded the gate evaluates it and the decision is recorded on the single writer.
- `examples/k8s-zone-failover.toon`: a `kind: dr` zone-failover drill (cordon and drain one zone's node, verify recovery inside `rto_target_s`, uncordon) using the native Kubernetes plugin, with availability objectives for the during and post phases.
- Kronika demo: the seeded experiments carry disciplines and targets, and the stack mounts demo workload manifests (`KRONIKA_MANIFESTS_DIR`) so the Resilience page shows coverage and manifest findings out of the box.
- Web: a `/posture` page that opens with ranked risks and coverage gaps, then the posture score per target; operators accept findings inline. ECharts light and dark themes (`data-theme` on `<html>`: `dark` default, `light`, or `auto` for the OS preference), a forecast fan-chart component, and Playwright coverage that asserts on chart options.
- Forecasting: the new `tumult-forecast` crate defines a provider interface (quantile forecasts with model, version and weights-hash provenance), a built-in deterministic Holt-Winters provider with empirical residual bands, a series resampler (regular step, gaps kept, 32,768 points at most) and pure functions for counterfactual impact, recovery time and steady-state checks. Under eight observed points the forecast is flat and flagged `insufficient_history`.
- `GET /api/forecast?metric=&target=&env=&range=&horizon=` returns a semantic metric's series with a forecast band, cached in the new `forecasts` lake table (schema v19) together with its provenance. `GET /api/runs/{id}/impact` compares each probe's samples with a counterfactual and reports normalised impact and recovery time per probe; runs without pre-fault samples are backcast from the post phase and say so (`reference`).
- Optional Timestral sidecar `tumult-forecastd` (`forecastd/`, Compose profile `forecast`, `deploy/k8s/tumult-forecastd.yaml`), selected with `TUMULTD_FORECAST_URL`. Unset or unreachable, the daemon uses the built-in provider and reports why in `provenance.fallback_reason`. The image bundles no model weights; see the [forecasting guide](docs/guides/forecasting.md) for fetching them and for air-gapped hosts.
- Forecast sidecar resilience: a failing sidecar opens a circuit breaker, so later requests get the Holt-Winters fallback at once (`fallback_reason: circuit_open`); after `TUMULTD_FORECAST_COOLDOWN_S` (default 30, `0` disables) the circuit is half open and a single request probes the sidecar. Only a 400, 413 or 422 from the sidecar (`rejected`) falls back for that request alone, and a rejected half-open probe leaves the circuit half open; a sidecar with no slot to spare (503 with `Retry-After`, or 429) is `busy` and likewise costs only that request, unless it is busy every time: eight busy answers in a row, or busy answers spanning more than the cool-down, with no forecast in between, open the circuit. A busy answer's `Retry-After` (whole seconds, at most 30) keeps that series from the sidecar until it has passed; every other status opens the circuit, 401, 403, 404 and a bare 503 included (408 as `timeout`). The daemon has at most four calls to the sidecar under way and answers one more from the fallback (`busy`) without sending it. A request beyond the sidecar's limits is turned down before the breaker is asked. `fallback_reason` is a code (`unreachable`, `timeout`, `bad_response`, `rejected`, `busy`, `circuit_open`); the detail is logged in fields (`error.type`, `error.message`). Forecast cache rows are per provider and per context window: a Holt-Winters row never answers for the sidecar, and a 14 d view is never answered with a forecast fitted on 24 h. The cache is bounded: forecasts are fitted at one of four horizons (24, 96, 384, 1,024) and cut to the one asked for, each series keeps its newest 128 rows, and rows older than 30 days are pruned 256 at a time (new index on `created_at_ns`, additive, still schema v19).
- Forecast bands have a floor taken from the reference samples only, never the fault's (1 % of their spread, or 0.1 % of their level when they do not vary; half the observed step; `1e-9` when all of that is zero; strays such as an earlier incident in the baseline and differences that are float noise are set aside first, and a reference that never moved takes a plausible step from the run's series; no step is larger than the smallest gap between a core value and its neighbour in the run's series, so a lone stray among constants does not set it), so a flat or exactly periodic probe gets an impact instead of `null` or a float-noise multiple, a fault a thousand times the baseline cannot hide a post phase that stayed shifted, and a large-offset gauge keeps a band of its own spread. A floored band is flagged `degenerate_band` in both endpoints and in the Impact panel. Both endpoints also give their instants in milliseconds for browsers.
- Run impact: the run-level `recovery_time_s` is `null` as soon as one evaluated probe did not recover, with the new `unrecovered_probes` and `evaluated_probes` counts in the response and in the Impact panel. A probe that was not sampled at least three times after the fault and was not outside its band at the last of them is `undetermined` rather than unrecovered (`recovery.status`, `undetermined_probes`): it does not null the headline and the panel shows it apart. The run-level `recovery_status` names the state outright: `recovered`, `unrecovered`, `undetermined`, or `not_measurable` when no probe could be evaluated, which the panel prints as "not measurable" instead of "not recovered".
- Forecast telemetry: spans `forecast.produce` and `forecast.sidecar_call` with an `outcome` attribute, and counters `tumult.forecast.fallbacks`, `tumult.forecast.breaker.transitions` and `tumult.forecast.cache.lookups`. A half-open probe handed on after a `rejected` or `busy` answer counts as a transition to `open`. A request that found every sidecar slot taken sets `forecast.sidecar.slots_exhausted` on its `forecast.produce` span and is logged at most once in ten seconds.
- `tumult-forecastd` enforces its weights pin: the default model loads revision `bdd20cfc15a3` and must hash to the tested SHA-256 (`FORECASTD_WEIGHTS_SHA256`), verified before the weights are opened; on a mismatch the service exits with status 1. The digest frames each file with the length of its name and of its content, and the model loads from a private read-only copy of the bytes that were hashed, so files swapped after the check are not loaded (the temporary directory must be writable). Other sizes need both values set. The service bounds its input (8 series, 8 covariates, 8 MiB), answers `400` for values that are not numbers and for inputs the model refuses, and runs inference off the event loop. At most `FORECASTD_MAX_CONCURRENT` (default 4) requests are in hand at once; one more is answered `503`, a body that has not arrived within 30 seconds `408`, stalled or dripped a byte at a time, on the uvicorn and the standard-library server alike, and a body nested too deeply to parse `400`. It logs one JSON object per line on stderr (`timestamp`, `level`, `logger`, `event`, `message`, `fields`; uvicorn, warnings and uncaught exceptions included; `FORECASTD_LOG_FORMAT=text` for a terminal), with constant messages and client- or model-supplied strings cut at 1 KiB. The image is built from a hash-locked `requirements.lock` on a digest-pinned base, without `git` or `curl`; the Compose service runs read-only with all capabilities dropped. URLs in a logged error, under any scheme, lose their credentials, path parameters, query string and fragment (the text is cut to its limit first, and the redaction reads it in linear time), a value whose `__str__` raises or a record that cannot be formatted still leaves a line (`log.unformattable`), a closed stderr no longer fails the request that logged, and a client that hangs up mid-body is `http.client_gone` at INFO (status 499 in the access log) instead of `forecast.failed`.
- The Impact panel tells a failed request (`role="alert"`, with the reason) from a run without probe samples, announces loading, labels its charts for assistive technology and prints the fallback reason.
- `tumult-forecastd` runs the released Timestral model (`timestral` 1.0.0, pinned by commit) and reports the weights revision and the SHA-256 of the loaded files; the daemon's `provenance.version` reads `<model id>@<revision> (timestral <version>)`. New settings `FORECASTD_MODEL_REVISION` and `FORECASTD_THREADS` (default 4). `FORECASTD_MODEL=stub` remains as a labelled offline mode. Real-model tests and a live proof (`scripts/proof/rip-phase3-forecast/proof.sh`) cover the path; measured CPU latency and memory are in the forecasting guide.
- Run impact, post-phase backcast: post samples still recovering right after the fault are left out of the backcast context and of the post-phase band, so a slow recovery no longer drags the counterfactual towards the fault level. A rare stray far outside the interquartile range of the kept samples is a gap in the context; values that are common are never gapped.
- `tumult-forecastd` under FastAPI: `POST /forecast` read its body as a missing query parameter and answered 422, and a body that is not JSON answered 500; both fixed (the stdlib server was not affected).
- Web: an Impact panel on the run page shows observed against counterfactual with the 80 % band, the fault window, peak and recovery marks, and the model that produced it.
- Browser-based Chaos Lab with four bounded fault simulations, measured recovery, downloadable Tumult evidence, a learning guide, and optional OpenAI/Claude/Ollama tutoring. Start from `chaos-lab/` with Docker Compose.
- OTel-Arrow (OTAP) ingest: tumultd serves the three `otelarrow` stream services (`ArrowTracesService`, `ArrowLogsService`, `ArrowMetricsService`) on the OTLP/gRPC listener, behind the same `KRONIKA_INGEST_TOKEN`, with per-batch `BatchStatus` acks that wait for the single writer. Arrow IPC tables (dictionary-encoded, zstd-compressed, delta-encoded ids) are decoded back into the OTLP request types and go through the same `tumult-otlp` conversion, so promoted columns and attribute maps are identical to the OTLP path. The Collector example (`examples/otel/`) exports with `otelarrow` (contrib 0.157.0), with a commented OTLP fallback, and the exporter default gRPC compression (`zstdarrow1` to `zstdarrow9`) is accepted; `scripts/proof/otap/proof.sh` proves the path against a real Collector container.
- OTel-Arrow receiver hardening: declared row counts, IPC body lengths and decompressed buffer sizes are checked against documented limits (`KRONIKA_OTAP_MAX_ROWS`, `_MAX_ATTRIBUTES`, `_MAX_DECODED_BYTES`, `_MAX_MESSAGE_BYTES`, `_MAX_STREAMS`, `_MAX_CONCURRENT_DECODES`, `_STREAM_IDLE_SECS`) before anything is allocated; duplicate ids, orphan rows, trailing record batches and duplicate payload types fail the batch instead of being dropped; an undecodable batch is acked `INVALID_ARGUMENT` and its stream closed with an error; a failed lake write is acked `UNAVAILABLE` so the exporter retries; read errors, idle streams and decode panics end the stream with an error status, never a clean close. Decoding runs on the blocking pool, the gRPC listener has stream, concurrency and keepalive limits, rejected ingest tokens are logged at WARN, and the generated gRPC clients are no longer compiled into production builds (`otap-client` feature).
- OTel-Arrow receiver, second hardening round: Arrow IPC is decoded by a checked reader (`tumult-ingest::otap::ipc`) instead of the `arrow-ipc` stream reader, so malformed messages (buffers outside the body, variadic buffer counts, union columns, short buffers, bad offsets or dictionary keys) are refused with `INVALID_ARGUMENT` instead of panicking, which aborts a release daemon; only the column types OTAP uses are accepted. New limits: bytes retained per stream and across streams (`KRONIKA_OTAP_MAX_STREAM_RETAINED_BYTES`, `_MAX_RETAINED_BYTES`), dictionary deltas (`_MAX_DICTIONARY_DELTAS`), a per-batch deadline (`_BATCH_DEADLINE_MS`), streams per connection (`_MAX_STREAMS_PER_CONNECTION`), stream lifetime (`_STREAM_LIFETIME_SECS`), ack timeout (`_ACK_TIMEOUT_SECS`), refused batches per stream (`_MAX_REJECTED_BATCHES`), and fixed caps on fields, dictionaries, schema id and field name length; every variable is clamped to a documented maximum. Required columns must be present, trace and span ids must have the right length and not be zero, tables of another signal and payload type `UNKNOWN` fail the batch. The gRPC listener limits connections in total and per peer (`KRONIKA_GRPC_MAX_CONNECTIONS`, `_PER_PEER`; unary OTLP shares them). Peer-chosen text is truncated and escaped before it is logged or returned, and peer-triggered warnings (including rejected tokens on OTLP/HTTP) are rate-limited with a suppressed count. A batch over a limit is acked `INVALID_ARGUMENT` before its stream closes, so the exporter does not resend it forever. A metrics batch is written in one transaction. The decode permit is held until the batch is stored.
- OTel-Arrow receiver, third hardening round: a connection that has not finished the TLS handshake and sent the HTTP/2 preface in time is closed (`KRONIKA_GRPC_HANDSHAKE_TIMEOUT_SECS`, default 10), connections have a maximum age with a grace (`KRONIKA_GRPC_MAX_CONNECTION_AGE_SECS`, `_GRACE_SECS`), TCP keepalive is set on accepted sockets, and a peer is an IPv4 address or an IPv6 /64. One connection and one peer get a share of the retained bytes (`KRONIKA_OTAP_MAX_CONNECTION_RETAINED_BYTES`, `_MAX_PEER_RETAINED_BYTES`, an eighth of the pool by default): a client over its own share is acked `INVALID_ARGUMENT`, only a shortage others caused is `UNAVAILABLE`. One peer holds at most half the stream slots (`KRONIKA_OTAP_MAX_STREAMS_PER_PEER`) and waiting batches are decoded peer by peer in turn. Behind a proxy or NAT all clients are one peer; raise the per-peer variables there. A retained dictionary is validated once, when it arrives, and the key and cast loops run under the batch deadline. The zstd frame headers of a buffer are checked against its declared size before memory is allocated. The ingest token is checked before a unary OTLP/gRPC message is decoded, and a rejected-token warning carries the peer address. Peer text in a log line is a quoted value with quotes escaped, and warnings are rate-limited kind by kind. Both listeners are bound before any background work starts; a bind failure stops startup.
- OTel-Arrow receiver, fourth hardening round: with an ingest token, a gRPC connection must make an authorised call within `KRONIKA_GRPC_AUTH_TIMEOUT_SECS` (default 10) of being accepted, and until it has it gives its place to a newcomer when the listener, its peer or its IPv6 site is full, so connections that only complete the handshake and answer pings can no longer keep clients out; an authenticated connection is never closed for one that is not. Without a token the listener cannot tell clients apart and behaves as before (documented with the arithmetic). The listener does the TLS handshake itself (`tumult_ingest::listener::Incoming::with_tls`; `grpc::router_with_token_tls` is removed) and its deadline ends only when the handshake is complete, not on the first bytes, which a ClientHello offering early data could use to stay for good. IPv6 peers share a /48 allowance (`KRONIKA_GRPC_MAX_CONNECTIONS_PER_IPV6_SITE`) on top of the /64 one, and link-local peers are keyed by address and interface. An accept error such as running out of file descriptors makes the listener back off 200 ms instead of spinning. A string or bytes dictionary column that would expand past 32-bit offsets is refused with `INVALID_ARGUMENT` instead of aborting the daemon, and the keys of an expanded dictionary are charged to `KRONIKA_OTAP_MAX_DECODED_BYTES`.
- Load profiles as first-class config: `load.profile` is `ramp` (`start_vus`, `ramp_up_s`), `spike` (`peak_vus`, `after_s`, `hold_s`) or `soak` (`sample_interval_s`), validated against `duration_s` and rendered through one tool-agnostic plan (`runner::load_profile`) that k6 turns into `--stage` arguments.
- A second load tool behind the same boundary: `tool: oha` (`script` is the URL) runs the plan window by window, parses oha's JSON summary, checks `thresholds` against the aggregate, and streams one sample per window into `load_result.samples`; a soak therefore produces a time series. Requests in flight at a window's end are waited for and measured (`-w`), unanswered ones become timeout errors (`-t`, `TUMULT_OHA_REQUEST_TIMEOUT_S`, by default the window's length up to 30 seconds, three quarters of it for a window under two seconds), and windows are at least one second. Windows keep to the plan's clock: a window that ran over shortens the next one, or skips it when less than half its slot is left. The journal records planned against completed windows (`load_result.execution`), each sample's real length, and an explicit `aborted` marker; a truncated plan never meets its thresholds. A guard halt or an interrupt aborts the load before the rollbacks and keeps its completed windows and the partial one, a flat load included; a declared load that left no evidence fails the run (and still rolls back as a deviation would), and one that missed a declared threshold or its plan makes it `deviated`. A window nobody answered is recorded and deviates the run only through a declared threshold, with oha as with k6, and so does a slot lost behind such a window (`execution.lost_to_unanswered`): a blackout is not a truncated plan. `load_executor_for` selects the adapter for the CLI, gameday and MCP run paths; `tool: jmeter` now fails at start instead of silently running k6. `--load oha` on the CLI, `load_tool: oha` on the MCP gameday tool.
- Runs record the version they measured: `target.version` in the definition or `tumult run --target-version` (`version_source: declared`), otherwise the runner asks at the end of the run which `service.version` the target's spans carried inside the run's window in the run's environment and freezes it in the journal (`observed`); CLI runs that auto-ingest ask the daemon or the local lake, daemon runs read their own lake. The lake keeps it per run (`experiments.target_version`, `version_source`) together with how the load was executed (`load_results.aborted`, `truncated`, `planned_windows`, `completed_windows`, `unanswered_windows`, `lost_to_unanswered`, `sampled_duration_s`) and a `service_version_sightings` rollup the writer maintains with every span insert; all additive, the schema stays at v18. A run whose version has to be observed adds up to about five seconds at its end while the runner asks until the answer settles.
- Web: a `/performance` page with a target picker, the baseline and candidate latency distributions, the delta with its confidence interval, the verdict with how the versions were selected and attributed, per-side counts of partial runs and unanswered windows, the stored verdict history, and an operator-only action that stores the verdict.
- The lake stores streamed load samples as `probe_samples` series (`load.throughput_rps`, `load.latency_p50_ms`, `load.latency_p95_ms`, `load.latency_p99_ms`, `load.error_rate`, phase `during`) next to the run's probe samples.
- Star Map: `GET /api/starmap` assembles organisation units, ICT entities, systems, components, services, workloads and experiment definitions into one graph per request (`range` up to `30d`, `env`, `focus` with `depth`, `kinds`, `budget` with clustering per organisation unit, `include=runs`), with evidence, gap, risk and suppression blocks per node and nothing persisted. `org.yaml` assignments take `entities` globs that place ICT entities under teams; workload manifests join the map through `resilience.target.*` and `ict.entity.id` labels. The web `/starmap` page draws it with a deterministic radial layout and evidence, risk and conformance lenses, shows untested nodes as dashed gaps and suppressed findings dimmed with who accepted them and until when, keeps range, environment, lens, selection and focus in the URL, and replaces Topology (`/topology` redirects; `GET /api/topology` stays as a compatibility view keyed on the target system). Entity ids that differ only by case are one node (`ent:<lower-case id>`, labelled with a spelling that was reported), the way `org.yaml` patterns match them; one that any reporter spells other than in the agreed form (`cif-0042`: lower-case segments joined by `-`, at most 63 characters) is flagged `malformed_id`, and an entity whose telemetry names several owners, or an owner other than the one in `org.yaml`, is flagged `multiple_owners` or `owner_conflict`. Entities and organisation units carry a `rollup` of what sits below them (systems, untested and stale systems, failed runs, open and suppressed risks, gaps), so one tested system does not hide five untested ones. Id segments percent-encode `/`, `|` and `%`; a definition known only by name is `def:name/<name>`. The response is cached for 30 seconds per parameter set and set of scopes, carries an `ETag` and answers `If-None-Match` with `304`. The cache is bounded (64 maps, 64 MiB, expired maps are dropped on a read) and concurrent requests for the same map share one read of the lake, also when that map could not be kept: those who waited for it are handed it unless they asked after a write it does not show. Over all maps and callers the daemon reads the lake for at most 4 maps at once, lets at most 64 requests wait and none longer than 10 seconds; a request beyond that is `503` with `Retry-After: 2`. The window of a map ends when the lake is read, not when the request arrived, so a request that waited through a write shows it. `Cache-Control: no-cache` on the request reads the lake again, at most once per 2 seconds per map, so no client can make the daemon read it in a loop. Every write a map shows drops the cache (suppressing a risk, adding, verifying, rejecting or importing a manual record, importing a journal, storing a performance verdict), and a map built from the state before such a write is never kept. The graph tables are read up to 50 000 rows each; a map built from a longer table says `truncated: true`, the page says it is incomplete and the daemon log names the source that reached its limit (no request parameter narrows these reads). An entity `focus` resolves whatever its case (`focus=ent:CIF-0042`), and `focus` in the response is the id of the node that was looked for. `counts.risks_unplaced` leaves out findings on nodes the caller's scopes hide. Each assembly is traced as a `starmap.assemble` span (range, environments, nodes, edges, clustered). The page has a keyboard-reachable node list with a filter, moves focus into the evidence drawer and back, closes it on Escape (not while typing in the filter) and describes the chart to assistive technology; every chart in the UI is an image with a label, or no image at all when it has none. SLO, DORA and maturity overlays are reported as unavailable. See `docs/guides/star-map.md`; live proof in `scripts/proof/starmap-step1/proof.sh`, and `scripts/demo-check.sh` asserts the map of the Krönika demo (`scripts/starmap-check.py`, which only reads unless it is given `--write`).
- `GET /api/experiments` takes `name` for the runs of exactly one experiment name (at most 200 characters; an empty `name=` is `400`); `q` stays the substring search.
- Performance regression verdicts per `service.version`: the pure `tumult-perf` crate computes p50/p95/p99 of a baseline and a candidate sample set, a seeded percentile-bootstrap confidence interval on the difference, and an `improved` / `unchanged` / `regressed` / `inconclusive` verdict against a noise margin. `GET /api/perf/{target}` compares two versions of the target inside one environment (`env=`, or the only environment that can answer; a request that spans several is a 400, never a mix): the two deployed latest, or the ones `baseline=` and `candidate=` name, with `selection` in the answer. Which version reported last plays no part, so the same request against the same runs gives the same verdict. Runs inside the lookback (`range=`, 30 days by default) are attributed by the version they recorded (`declared` or `observed`), older runs from the target's spans in exactly the run's environment (`inferred`: the version that served nearly all requests inside the run, else the last span up to an hour before it), and runs with no version are counted in `unattributed_runs` with the reason. Aborted and truncated runs are counted per side and left out of the samples unless `include=partial`; unanswered load windows are reported per side and more than a tenth of them is never `unchanged` (see Changed for the rule). Versions compare as numbers (`1.10.0` above `1.9.0`). The route is a pure read; `store=` is a 400 on `GET` and `POST`. `POST /api/perf/{target}/verdicts` (operator role) appends the verdict and its environment to the new `perf_verdicts` table (schema v18) and is idempotent (a retry with the same evidence answers 200 `duplicate: true` and appends nothing); `GET /api/perf` lists the targets with runs and `GET /api/perf/{target}/version` answers which version served a window; `tumult perf <target> [--baseline V] [--candidate V] [--store]` turns it into an exit code and fails when `--store` did not store. Environments are read from `resilience.target.environment`, `deployment.environment.name` and `deployment.environment` and matched exactly. Robustness examples (`examples/api-malformed-input.toon`, `examples/api-saturation.toon`, `examples/checkout-soak-oha.toon`) and a guide (`docs/guides/performance-regression.md`).
- DORA coverage and maturity score. The requirement registry is selected by entity profile (`full`, `simplified`, with `microenterprise` and `tlpt_designated` flags), so the simplified framework replaces the Arts. 5-15 rows. Business functions, their legal entity and the services behind them are declared in `org.yaml` (`legal_entities`, `functions`) and stored in the new `ict_legal_entities`, `ict_functions` and `ict_function_services` tables (schema v20, additive); each function gets a stable register code `F<n>`. `GET /api/dora` and `GET /api/dora/{article}` report coverage per article and function with not applicable, unknown and no events kept apart from the ratio, and an evidence status per cell (None, Designed, Existing, Operating after 180 unbroken days) from a daily snapshot (`KRONIKA_SCORE_SNAPSHOT_INTERVAL`). `GET /api/maturity` gives an internal level 1-5 from five pillars with profile weights, gates and a target, per node (`by=node|entity|org`) with a roll-up in which an unknown node counts at the floor and the weakest critical child caps its parents; the cap names the node to fix. The score page gains a DORA view (`/scores?view=dora`). `ict.entity.id` is checked against a fixed form: the register refuses a malformed id, ingest keeps it as received and flags it, and `GET /api/otel/conformance` lists `malformed_entity_ids`. Every threshold and weight is a named house parameter, overridable under `score:` in `org.yaml`. Guide: `docs/guides/dora-score.md`; proof: `scripts/proof/dora-score/proof.sh`.
- DORA score, what a number rests on. Operating counts only the days the daily job stored (`requirement_status_daily`): a day that was not stored breaks the streak and is never filled in from the evidence. The maturity history shows what was stored on the last stored day of each quarter (new `maturity_daily` table, schema v20) and `no data` for a quarter without one; daily rows are kept 800 days. A declared feed is never scored: each response lists `feeds` with `declared`, `connected` and the reason, and a pillar that is unknown or left out passes no gate. Every score response and the page carry a `params` block (source, every overridden key with its default, or the fallback to defaults with the reason when the `score:` section is refused), `register_state` (`ok`, `stale`, `invalid`, `none`) with its reason, `profile_overridden` for `?profile=`, and `scoped` with a note for a caller limited to some environments. House parameters are range-checked. The org file and the manifests are read again every `KRONIKA_REGISTER_RELOAD_INTERVAL` (default `60s`), and score responses are reused for `KRONIKA_SCORE_CACHE_TTL` seconds (default `5`). The headline carries the unknown share of the rolled-up index. Art. 26(1) takes a manual record of the new exercise type `tlpt` only. Rows limited to critical or important functions by the house rather than by the provision carry `scope_basis: house` and a "house scope" label; the Art. 6(5) row has no yearly window for a microenterprise.
- DORA score page: the evidence of a row opens in a drawer instead of raw JSON, the heatmap has a table alternative, charts have text labels and toggles say which view is on.
- DORA score, declarations and stand-ins. What `org.yaml` says of a function scores nothing on its own: a `test_plan`, `scheduled` or `last_assessed` alone leaves the Art. 24(1) programme row and the criticality-assessment row at coverage 0 and Designed until the lake holds a run or a record. An org file refused after a valid one leaves the last valid parameters in force (`params.source: last_valid_org_file`, `params.held`); a daemon that has never read a valid one scores with the defaults and stores no daily snapshot meanwhile (`snapshot.skipping`, `snapshot.skipped`, `snapshot.reason` in every score response, a notice on the page, a warning in the log). The snapshot job also checks for a new UTC day between its intervals, so a day is not stepped over. House parameters are bounded so that no threshold can be switched off: thresholds and bands above 0, `gates.l3_max_unknown_share` below 1, day counts within 1 and 3650. The proof tool `dora_store_status_days` writes its days with the source `proof`; a daemon counts them only with `KRONIKA_SCORE_PROOF_DAYS=1`, and then every score response (`proof_days`) and the page say that proof days are in use. A caller scoped to some environments that asks for a `lei` outside them gets the same refusal as for an unknown one.
- DORA score, no parameter credits what was not ingested. `score.rollup.unknown_floor` is fixed at 1 (any other value is refused) and a node without evidence is level 1 whatever its gate says. `score.expected_status` takes 2 (existing) or 3 (operating) only, and a row that is Designed from a declaration never meets an expectation. Criticality, discipline, SLO and unassigned weights are at most 1000 and finite, `freshness_decay_fraction` is at most 1, and each `conformance.levelN` names at least one key. An org file that breaks one of these is refused with the reason, as for any other parameter. While `KRONIKA_SCORE_PROOF_DAYS` is on the daily job stores no day, so nothing scored on proof days is left in the history.
- `tumultd_score_snapshots_skipped_total` on `/metrics` counts the daily score snapshots that were not stored while the default parameters stood in for a refused org file.
- `tumultd_malformed_entity_ids_total` on `/metrics` counts every malformed `ict.entity.id` received; the log has at most one warning per minute.
- Entity events (off by default, `KRONIKA_ENTITY_EVENTS=1`): OpenTelemetry entity events arriving as log records over OTLP/gRPC, OTLP/HTTP or OTel-Arrow are stored as entities instead of log lines. Both wire forms are accepted and normalised into one row: the specification form (`EventName` `entity.state` / `entity.delete`, `entity.*` attributes, interval in seconds) and the Collector's earlier form (`otel.entity.event.type`, `otel.entity.*` attributes, interval in milliseconds). The `host` event of `host_metrics`, which carries no id, takes its identity from the resource's `host.id`. Lake schema v21 adds `entity_versions` (one row per distinct state: identical heartbeats only move `last_seen_ns`, a changed state opens a new row, a delete marks the latest row, a later state brings the entity back) and the view `entities_current` with `liveness` (`live`, `expired` after three missed report intervals, `gone`). Nothing in an entity event is verified: the daemon has exactly one ingest token, so any holder of it (or any local process when no token is set) can assert, change, suppress or delete any entity in any environment it names. `environment` is chosen by the sender, and liveness, ownership and tier are claims that override nothing; whatever reads entities next must not treat them as verified. Each row records its `wire_form`, its `environment` and its `observer` (`token:default` or `anonymous`), which is a record and decides nothing: a delete is accepted whatever observer opened the row. A description is stored through an allow-list: the semantic-convention keys of `host.*`, `os.*`, `service.*`, `deployment.*`, `cloud.*`, `ict.*`, `container.image.*` and the names, uids, timestamps and status of Kubernetes objects are kept (the table is in the guide), and every other key is removed, labels, selectors and annotations included, unless `KRONIKA_ENTITY_LABEL_ALLOW` names the label or `KRONIKA_ENTITY_ATTRIBUTE_ALLOW` names the key; a relationship is reduced to its type and the type and identity of its target. Removed keys are counted in `tumultd_entity_event_keys_filtered_total`. An event that cannot become a row (no type, no identity, malformed, an identifying value that is not a string, oversized) is dropped, not stored as a log, counted in `tumultd_entity_events_dropped_total{reason}` and logged at a bounded rate; `tumultd_entity_events_total{outcome}` counts what the store did with the rest. The sender is told: the answer to the export, over OTLP/gRPC and OTLP/HTTP, carries `partial_success.rejected_log_records` with the reasons for every entity event that was accepted and not stored (OTel-Arrow has no such field). A state without a report interval keeps the interval the entity has; a control character or a Unicode format character in a type, an identity, a relationship type, an environment or a schema URL makes the event malformed. The table is bounded: an entity keeps its 100 newest rows per environment, an environment holds at most 50 000 entities (`KRONIKA_ENTITY_MAX_PER_ENVIRONMENT`) and the lake four times as many. At a bound the daemon makes room before it refuses: entities that are gone or expired are evicted, the one longest unheard of first, and then entities that report once and were not heard of for 24 hours (`tumultd_entity_evictions_total{reason}`); a state for a new entity is refused only when nothing can be evicted (outcome `entity_limit`, the rest of the export is stored). An entity that is gone or expired is removed with its rows 30 days after the daemon last heard of it; `tumultd_entity_versions_pruned_total{reason}` counts removed rows and `tumultd_entity_versions` is the size of the table. `DELETE /api/entities?environment=&type=` removes the entities of one environment, of one type or of all, with their history (Admin, confined to the caller's environment scopes, on the single writer, written to the log as `ingest.entity_events.purged`; a refused or failed attempt is logged at WARN as `ingest.entity_events.purge_refused` / `purge_failed` with who asked for what). One export stores at most 10 000 entity events (the rest are dropped with reason `export_limit`, the export is accepted), and the writer folds them with a fixed number of statements: 5 000 events take about a quarter of a second where they took 13 s one statement at a time. `GET /api/entities?type=&liveness=&range=&sort=&limit=&cursor=` and `GET /api/entities/{key}/history?environment=&limit=&cursor=` read them (Viewer, confined to the caller's environment scopes). Both answer one page of at most 1000 rows (100 unless asked) and about 4 MiB, with `total`, `truncated` and a `next_cursor` to continue from; the history names the environment of every row and lists the environments the key exists in. Entities are listed by key, so a walk through the pages returns every entity once whatever reports meanwhile; `sort=recent` lists the one received last first, without that promise, and `range` is measured on the time of receipt, as liveness is. A client percent-encodes the whole key to put it in the path. With the flag off an entity event is a log record as before, stored whole (the allow-list does not apply to `logs`), and an export without entity events is stored the same either way. No graph, Star Map or UI change yet. See `docs/guides/entity-events.md`; live proof against a Collector container in `scripts/proof/entity-events/proof.sh`.
- Log records keep their event name and scope attributes: `logs.event_name` and `logs.scope_attrs` (schema v21, nullable, additive), on the OTLP and the OTel-Arrow path. `GET /api/logs` is unchanged; the Parquet export of `logs` has the two columns.

### Fixed

- **BREAKING for Prometheus and Mimir pipelines (delta metrics):** counts no longer grow by themselves on a long-running daemon. Tumult exported its counters as cumulative totals every interval, and the store added every export up, so each run that the daemon executed (GameDay steps, schedules, API runs) was counted again each minute. The Overview pass rate drifted, and long CLI runs were affected the same way. Tumult now exports counters and histograms as deltas. A Prometheus or Mimir pipeline needs the collector's `deltatocumulative` processor (added to the collector configs here) or `OTEL_EXPORTER_OTLP_METRICS_TEMPORALITY_PREFERENCE=cumulative`. Rows already stored are not corrected.
- The Krönika demo GameDay no longer stops at `pending_approval`. Unbound executions are T3, and the approval queue cannot release a T3 operator request, so no autopilot policy could help. The demo seed now registers the GameDay, binds its four reviewed experiments to `dev` and runs one campaign that `bob` approves. Approving an unbound run now answers `422` with `"missing": "execution_binding"` and says what to do, and every refused approval is logged.
- `tumultd`: a slow start no longer loses the daemon's first telemetry and logs `BatchLogProcessor.ExportError`. The daemon exported to its own OTLP listener before that address was bound; export now begins once it is. Events logged before that point (opening the store, the bind guard) are on stderr only.
- The one-command demo starts its MCP server again: the compose command replaced the image arguments and dropped `--transport http`, so since 2.22.0 the container spoke stdio, exited and never became healthy.
- `tumult-ssh`: tracing a remote command longer than the preview limit no longer panics when the cut falls inside a multi-byte character.
- `tumult-agentic`: the `output_truncation` fault no longer panics when its byte limit falls inside a multi-byte character; the body is cut at the start of that character.
- `tumult-clickhouse`: the `clickhouse.store.experiments` and `clickhouse.store.activities` gauges were set to zero after every ingest and never to anything else. They now carry the counts of the latest stats query, and ingest no longer touches them.
- `tumult-clickhouse`: the connect span no longer exports credentials from the configured URL. `server.address` is the host alone, `server.port` is new (only when the URL writes one), and `db.connection_string` is the URL without userinfo, query and fragment; a URL that cannot be read for certain, such as one with an unescaped `@` after the host, is recorded as `[redacted-url]`. The `Debug` output of `ClickHouseConfig` shows the URL in the same reduced form. Both go through the one sanitiser of `tumult_otel::logging`. The DDL preview event is cut on a character boundary.
- `tumult-clickhouse`: `connect_with_retry` no longer waits out a backoff after the last failed attempt. With the default settings a failed connect returns after 6 s instead of 14 s.
- The coverage radar on `/posture` draws: the radar chart was not registered with ECharts, so the panel stayed empty.
- No value from the lake can run script in a chart tooltip. Every tooltip of the web UI (posture, scores, traces, star map, DORA) is built by one helper that escapes each value (`web/src/lib/tooltip.ts`), and a test fails the build when a tooltip formatter is written without it or markup is put together by hand.
- The OTLP/gRPC trace, metrics and logs services accept gzip- and zstd-compressed messages. They took uncompressed messages only, so a Collector `otlp` exporter with its default compression (gzip) was refused with `UNIMPLEMENTED` and dropped what it had to send; `compression: none` is no longer needed. A compressed message is bounded by what it expands to (4 MiB), like an uncompressed one.
- The OTLP/HTTP routes (`/v1/traces`, `/v1/metrics`, `/v1/logs`) accept `Content-Encoding: gzip`, the default of the Collector's `otlphttp` exporter. A gzip body was read as if it were not compressed and refused with `400`; `compression: none` is no longer needed. A gzip body is bounded by what it expands to (4 MiB, as a message on gRPC; `413` beyond that); a body of several gzip members is read whole and bounded as one, and anything after a member that is not a member is `400`. The bound on the body as it is sent is now the same 4 MiB, compressed or not (`413` beyond that); it was 2 MiB, the default of the daemon's HTTP library, so a body sent as it is could not be as large as a gzip body could expand to. Any other encoding is answered `415` with `Accept-Encoding: gzip`: a body in an encoding the daemon does not read, such as zstd, was taken for protobuf before, so it was refused as malformed or, when its bytes happened to decode, stored as something else. No new crate: `flate2`, which `tonic` already brought for gzip on gRPC, is now a direct dependency of `tumult-ingest`.
- An `ict.entity.id` set on a span is bounded, flagged and counted like one set on the resource; a long malformed one was stored whole before.
- A malformed `ict.entity.id` can no longer run script in the DORA heatmap tooltip: chart tooltips escape every value from the lake. Such an id is stored cut to 63 characters (ending in `~`), never becomes a function or node of the score, and `GET /api/otel/conformance` bounds the list to 64 characters per id and 500 rows, with `truncated` flags.
- The sidebar scrolls its navigation when it is taller than the window, so the theme button stays reachable.
- `tumult-lake` builds without its default `duckdb` feature again (`tumult-clickhouse`).
- DORA citations corrected against the Official Journal text. Manual-record examples, the Kronika seed and the manual-entry placeholder cited a seventh paragraph of Art. 24, which has six: the yearly test is now `DORA Art. 24(6)` and the tabletop exercise `DORA Art. 11(6)`. `tumult_core::compliance::dora_ref_exists` checks a `DORA Art. N(p)` reference against a paragraph table, and a test runs every DORA row of the citation registry through it.
- Citation registry `2026.11`: Art. 25 no longer states a yearly frequency (that is the new Art. 24(6) row), Art. 26 applies to entities identified by the competent authority rather than "systemically important" ones, Art. 11 no longer covers backup, and backup and restoration have their own Art. 12 row. The DORA rows are dated 2026-11-13. The two new rows add the graph nodes `compliance:DORA/Art.24(6)` and `compliance:DORA/Art.12`.
- The DORA evidence pack traceability matrix lists "Art. 11(3), 11(4), 11(6)", "Art. 12(2)" and "Art. 24–25"; Art. 26 (threat-led penetration testing) is no longer listed as evidenced. `docs/regulatory-mapping.md`, `docs/testprotocol.md` and the retention table in blog post 9 are corrected to match: DORA sets no retention period for test evidence, and Art. 28 is third-party risk.
- CI: `scripts/check-citations.py` fails the documentation job when one of the corrected wordings reappears in a tracked text file.
- Performance verdict: an answer that is `inconclusive` because the baseline's quantile is censored no longer adds that "the verdict rests on the latencies" when the candidate also failed a few more requests. That note is given only when the latencies decided.
- Version history: a row of `service_version_sightings` that an earlier build wrote from a span stamped ahead of the daemon's clock no longer keeps its version out of the history until the clock gets there. The next span of that version within the clock bound begins the row anew and replaces the stale first sight, last sight, deployment start and `first_anchor_ns`.
- Version history: a span stamped before 2000-01-01T00:00:00Z (a clock never set, a timestamp of zero) is stored and left out of the version history, with a `lake.sightings.ancient_span_ignored` warning at most once a minute. It used to pin its version's first sight, and the bound late spans are measured from, at that time for good. Rows already written from such spans are not rewritten.
- Version history: the one-time backfill of an old lake finishes when a stored span is stamped at the largest timestamp there is (`i64::MAX`); it used to read that span again on every step and never report done.
- Kronika demo: `worker-process-kill` no longer races its own sampler. The worker is started by a `before_experiment` control and removed by `after_experiment`, the hypothesis probe only reads (`kill -0` on the pid file), and no `sleep` process outlives the run.
- Web: the sidebar navigation scrolls on a short window instead of pushing its last entries out of reach. Chart zoom and pan are reported once per frame, and a chart mirrors its option to `window.__tumultCharts` only where a test installed that registry.
- Web: the Overview "Experiments per day" chart names the runs of a day once and upright. Every run on a day column drew its own sideways label at the same place, so a busy day showed one unreadable smear over the bar; runs that start on the same x now share one marker counted as "N runs", and a lone run keeps its name. Labels sit above the line on the Metrics chart too.
- Web: the Star Map no longer ends with "Not available yet: slo, dora, maturity." Those overlays are reserved for after 3.0 and the API always reports them unavailable, so the line was always there and said nothing. The page now writes a line only when a source it draws (the graph, OTel conformance) could not be loaded, in plain words.
- DORA maturity: the "Maturity per node" heading no longer reads "no nodes on record" above a list of nodes. `rollup_headline` of `GET /api/maturity` was null whenever nothing capped the roll-up root, and the page took null for an empty roll-up; it is now `level N of target T` for an uncapped root, and the page says "no nodes on record" only when the node table is empty.
- Web: the span waterfall (experiment, run and trace pages) draws its grid in the lane of the bars, under the tick labels, down to the last row. The lines were placed across the whole width, over the span names and durations and away from their labels, and ran 1000 px past the last row out of the panel.
- `tumultd`: opening or reloading the Metrics page of the web UI shows the page again instead of the Prometheus text of the daemon, which has the same path. `/metrics` answers a request whose `Accept` header lists `text/html` first with the web UI; Prometheus, curl (`*/*`) and requests without `Accept` get the exposition under the same auth rules as before.

### Changed

- Release builds: the static musl binaries are compiled with GCC 14 (`Cross.toml` pins the cross images). The bundled DuckDB 2.0 does not compile with the GCC 9 of the older images.
- Web: the Posture page is now called Resilience, at `/resilience`. Old `/posture` links redirect to it.
- Web: the Star Map reads like a graph. Every node is a round, captioned circle coloured by its kind, every relation is an arrow with its name on it (`OWNS`, `IMPLEMENTS`, `RUNS_ON`, `TESTED_BY` and so on), and a node that only sits under its parent points to it with a thin grey `PART_OF` arrow. Each relation has its own colour and dash (`BROKE` thick and red, `PART_OF` thin and grey), so an arrow without a name still tells its relation. A relation name is written where the arrow has room for it and lands on no other caption, in the middle, nearer one end or below the line; hovering or selecting a node writes it on every one of its links; node captions sit on a small panel so a line under them never hides them, and two neighbours with the same name show their kind under it. A lens now changes the ring and the mark of a node, not its fill; no evidence, stale evidence and suppressed-only risks are a dashed, dotted or faded ring. The legend is one chip per kind and one per relation, with its line and count (click to hide the kind or the relation), and a short key. A node tooltip opens above the node, clear of its caption, and a faded node keeps its caption readable. Hovering or selecting a node keeps its links and neighbours and dims the rest; nodes with no link sit on a row below the map.
- Documentation and website are repositioned from chaos engineering to resilience intelligence: the README, landing page, quick start and guides index describe chaos experiments as one evidence source among several, the architecture document gains container and data-flow diagrams, and the platform walkthrough lists every Krönika page with its charts and evidence. No behaviour changes.
- **BREAKING:** **`tumult perf` fails on `inconclusive` by default, with exit codes of its own.** The default is now `--fail-on regressed,inconclusive`: `regressed` exits 3 and `inconclusive` exits 4 (it exited 0 before, and a regression exited 1); 1 remains a failed command and 2 a usage error. A gate that passes because nothing could be measured is not a gate. `--fail-on regressed` restores the old pass on `inconclusive`. `--range` and `--include partial` are passed on to the daemon.
- **A version that fails to answer is worse, not unknown.** The performance verdict looks at what became of the requests before it looks at latency. A candidate that left more than a tenth of its load windows unanswered while the baseline did not is `regressed` (`candidate_unanswered`; it was `inconclusive`); a baseline that did is `inconclusive` (`baseline_unanswered`, `both_unanswered`). A candidate whose share of failed requests is above the baseline's by more than one percentage point, and by more than chance (one-sided two-proportion test, z ≥ 1.645), is `regressed` (`failure_share`) whatever its latencies; the requests of partial runs count. The answer carries `reason`, `reason_codes`, per-side `requests` and `comparison.failure_share`; runs without request counts are named (`failure_data_missing`).
- **Timed-out requests count into the load percentiles.** The oha adapter reads a request given up on at its timeout as a latency of at least the timeout, so a window whose percentile falls among them reports the timeout and is marked censored instead of reporting the latency of the survivors. Each window records its requests sent, answered, timed out and errored (transport, status); k6 records its totals from `http_reqs` and `http_req_failed`. A verdict that would rest on a censored value being no more than it reads is `inconclusive` (`censored`). All additive columns; the schema stays at v18.
- **Performance verdicts resample whole runs.** The interval is a cluster bootstrap over runs (a run's windows stay together), percentiles weigh a window by the seconds it sampled, and a side needs three runs (`min_runs`) as well as twenty windows; fewer is `inconclusive`. The generator is seeded (`seed=`), so the same runs give the same interval. One or two runs per build no longer give a verdict.
- **Deployment order no longer depends on `range`.** The versions of an environment and their order come from everything the lake has seen; `range` bounds runs and samples only. The order is by each version's latest deployment: a version that returns after at least ten minutes of silence in which a later one reported is `redeployed` and becomes the candidate again (`versions_seen` carries `first_seen_ns`, `last_deployed_ns`, `redeployed`; `selection` is `latest_deployment` or `explicit`, with `selection_rule` in words). A redeployed candidate whose predecessor kept reporting beside it is a 400 that asks for both versions.
- **A stray request to the old build does not reorder versions.** A version that reports again after another took over is the latest deployment only once its return is ten minutes old and rests on at least 10 requests and 5 % of what the other version served from ten minutes before it; until then `GET /api/perf/{target}` answers 400 with `reason: unorderable` and names both versions, and `tumult perf` exits 4 (`inconclusive`). A candidate named alone is compared against the version it replaced, also when that version reported again later. A span stamped more than ten minutes before where a version was first seen to begin no longer moves its first sight back; the bound is held in `service_version_sightings.first_anchor_ns` (added with `ADD COLUMN IF NOT EXISTS`, the schema stays at v20) and does not move, so late spans one after another cannot walk a version ahead of an older one. A span stamped more than five minutes ahead of the daemon's clock is stored and left out of the version history (`lake.sightings.future_span_ignored`), where it used to pin its version as the latest deployment. Both warnings name version and environment and are written at most once a minute. CI gates should pass `--candidate`; `tumult perf` warns on stderr when `--fail-on` is given without it (a run that leaves `--fail-on` out keeps the default exit codes and is not warned).
- **A failure share needs evidence to be a regression.** The `failure_share` rule now requires `min_runs` runs a side that counted their requests, at least 100 requests a side and at least 5 failures beyond what the baseline's share would give. A difference over the margin that rests on less (1 failed of 1 against 0 of 2; 3 of 150 against 0 of 150) is `inconclusive` with reason `failure_share_unsettled` and says what is missing, unless the latencies say `regressed`: then the verdict stays `regressed` (`latency`) with the failed requests among the reasons, and `tumult perf --fail-on regressed` exits 3. A candidate that answered nothing stays `regressed` (`candidate_unanswered`).
- **A Parquet export restores a verdict by itself.** `tumult store export --output <dir>` writes the Parquet directory `tumult import` reads, now with `run_roots.parquet` (the root span of each run) and `version_sightings.parquet` (the version history of every service) beside the experiments, load results and probe samples; an export imported into an empty lake gives the verdict the first lake gave, where it gave 404 before. An import adds each row once: a second import of the same directory, or an import into a lake that holds some of its runs, no longer doubles the evidence windows.
- **Versions have one total order and a bound.** Versions that parse as numbers sort by semver precedence (`v` prefix, pre-release below the release, build metadata ignored then compared as text, numbers of any length) before everything else, which sorts as text. A version is at most 128 characters without control characters: `--target-version`, `target.version`, `baseline=` and `candidate=` beyond that are refused, a span's is stored cut and flagged.
- **Names and minimums of a perf request are bounded.** A target or probe longer than 256 bytes or holding a control character is a 400, as are `min_samples` above 100000 and `min_runs` above 1000.
- **An interval from few runs says so.** With three runs a side the bootstrap over runs has ten distinct resamples. The minimum stays at three; an interval drawn from fewer than five runs on a side now carries `comparison.low_run_count` and a reason that says so, which the stored verdict keeps; `tumult perf` says it in its headline and the Performance page beside the verdict. `tumult perf` takes `--min-runs` (1 to 1000) and `--seed`.
- **The clock-skew padding is the fallback, not the rule.** A run's own window is read first and the two-second padding only when the telemetry names no version inside it, at the runner and when the API attributes a run later; one request of the build before, a second ahead of the run, no longer makes the run mixed or pins it to the old version. A run with a load records an observed version only when the telemetry counted at least 1 % of the requests the load sent (`OBSERVED_MIN_LOAD_SHARE`); below that it records none and logs `experiment.target_version_thin`.
- **A window two versions shared is recorded as mixed.** A run's version is `observed` only when one version served at least 95 % of the target's requests (server and root spans, not all spans) inside the run's window, read two seconds wider at both ends for clock skew; otherwise the journal records `version_source: mixed` with the shares and the run is unattributed (`mixed_versions`). The CLI and the daemon ask again until the count settles (a second apart, five seconds at most), and a target is told apart by `service.namespace` when it names one. `GET /api/perf/{target}/version` returns the shares, takes `namespace=` and refuses a window wider than 24 hours.
- An old lake's version history is read back once, in bounded steps: two seconds at open, the rest by the daemon in the background, with `backfill: running` in the answer until it is done. Parquet export and `tumult import` carry the recorded versions, the load execution and the request counts, and the same runs give the same verdict after a round trip. `tumult run --no-ingest` with a daemon URL still asks the daemon for the version; with nobody to ask it says so on stderr.
- Web: the `/performance` page shows each side's requests and failure share, lost and censored windows, dropped samples, every run with how its version is known, the rule that chose the pair, redeployed versions and a running backfill. Chart tooltips are built from text nodes.
- **A method shorter than its load now deviates.** With `tool: oha` the load stops at the end of the method: the window in flight finishes and no further one starts, so a method that ends before `load.duration_s` leaves windows unstarted, the plan counts as truncated, `thresholds_met` is false and the run ends `deviated` even when no threshold is declared.. Keep the method at least as long as the load (a `pause_after_s` on the last activity does it). k6 differs: it is one process that runs its own `duration_s`; the run waits up to ten seconds for it after the method and then kills it, which leaves no summary, and since a declared load that left no evidence fails the run, a k6 load that outlasts its method by more than that ends `failed`, not `deviated`.
- **BREAKING:** `tumultd` logs JSON to stderr by default; it used to log text to stdout. One event is one line with `timestamp`, `level`, `target`, `event.name`, `message`, `service.name`, `service.version`, typed fields, and `trace_id` / `span_id` inside an OpenTelemetry span. stdout carries no log lines. Text is still what a terminal gets, and `TUMULT_LOG_FORMAT=text` forces it; `RUST_LOG` sets the level as before. Anything that scraped the daemon's stdout for log lines must read stderr and parse JSON.
- **BREAKING:** the daemon's default `service.name` is `tumultd` (was `tumult`), on log lines and on the OpenTelemetry resource. `OTEL_SERVICE_NAME` still overrides it; `tumult` and `tumult-mcp` keep `tumult`.
- Every binary (`tumultd`, `tumult`, `tumult-mcp`, `tumult-net-proxyd`) installs the same subscriber through `tumult_otel::logging::init`: JSON or text on stderr, one level filter, the OTLP log bridge. `tumult` and `tumult-mcp` default to `warn` and to `info` once an OTLP endpoint is configured. An unknown `TUMULT_LOG_FORMAT` or an unparseable `RUST_LOG` is reported as a warning event instead of being ignored.
- Log events have a stable `event.name` and a constant message; values are fields. Control-plane identifiers use the `resilience.*` names, errors are `error.message` and `error.type`, URLs are logged without userinfo, query, fragment or path parameters, and a URL that cannot be read for certain (an `@` after the first `/`, `?` or `#`, a host or port that is none, a scheme that is not a known one) is logged as `[redacted-url]` with no part of it shown; an error text that quotes a configured URL loses its user name, password and parameter values in any percent-encoding, is searched and kept up to 8 KiB, and becomes `[redacted]` as a whole when the credentials are too long to search for (one over 4096 bytes, or more than 16 KiB together); a `file://` URL is logged as `[redacted-url]`; and any string value is cut at 8 KiB on stderr and in the OTLP export alike. Guide: `docs/guides/logging.md`. Converted so far: `tumult-otel`, `tumultd`, `tumult-mcp`, `tumult-cli`, `tumult-net`, `tumult-ssh`, `tumult-report`, `tumult-agent-cli`, `tumult-agentic`, `tumult-clickhouse`, `tumult-cypher`, `tumult-plugin`; `tumult-api`, `tumult-core`, `tumult-ingest`, `tumult-lake`, `tumult-graph` and `tumult-compliance` log through the same subscriber but keep their old event shapes for now.
- **BREAKING:** a fatal error ends a binary with one `process.fatal` event on stderr (`error.message` holds the whole cause chain) and a non-zero exit code. The `Error: ...` text `tumult` printed before is gone; anything that matched on it must read the event. Panics are logged as `process.panic`. Both lines are written whatever `RUST_LOG` says (also `RUST_LOG=off`), and a closed stderr does not end the process. The standard panic message and backtrace follow the event when `RUST_BACKTRACE` is set.
- tumultd keeps the events of its own ingest path (`tumult_ingest` writer, gRPC, HTTP and OTAP, and the `tumult_lake` writer) out of its OTLP export; they are on stderr only. A record that could not be persisted was otherwise logged, exported to the same ingest and logged again without end. When a listener fails, telemetry is flushed before the listeners are stopped, and `process.fatal` is logged before that flush.
- **BREAKING:** `tumult run --output-format json` exits non-zero when the journal it should print cannot be read, decoded or encoded, with the cause in `process.fatal`. It used to print nothing (or an `{"error": ...}` object on stdout) and exit `0`; a script that took exit `0` for "the JSON is on stdout" was wrong before and now sees the failure.
- `tumult validate`, `tumult discover` and `tumult analyze` still write their human findings and warnings to stderr as text; see "Human diagnostics that stay text" in the logging guide.
- `tumult` diagnostics that were printed to stderr are log events: a skipped journal (`cli.journal.skipped`), a dropped configuration or secret key (`cli.config_key.skipped`, `cli.secret_key.skipped`), an unreachable daemon (`cli.daemon.unreachable`), a failed auto-ingest (`cli.ingest.failed`), a cancelled run (`cli.run.cancelled`). `tumult report` fails when the journal it should hash cannot be read, instead of recording the hash of an empty input.
- `tumult` no longer panics when the reader of its output goes away (`tumult run x.toon | head -1`): the run finishes, and its journal is written and ingested. Under the release profile the panic was an abort. `tumult analyze` and `tumult perf` are not converted yet.
- `tumultd` waits at most 15 seconds for its telemetry flush when it stops; a flush that hangs is reported as `daemon.telemetry.flush.timed_out` and no longer holds up the shutdown, and the process exits at most 5 seconds after its work is done.
- The ClickHouse connection retry warning no longer quotes the configured user name; the built-in `default` is redacted like any other, wherever the error text has that word.
- `tumult-net-proxyd` logs JSON to stderr. The parent keeps that stream in `tumult-net-<key>.log.d/stderr.log` under `$XDG_RUNTIME_DIR`, or under the temp directory when that is unset or unusable (directory `0700` and checked to be the user's own through an open handle, file `0600`, created exclusively and removed relative to that handle) while the proxy runs and removes it when the proxy is stopped or fails to start; the daemon stops writing to it before 1 MiB, ends it with one `logging.output.limit_reached` line and still writes its `process.fatal` or `process.panic` event after that. A proxy that fails to start is reported with the `error.message` of its last log line. A failed or refused `kill` of a proxy is logged instead of dropped.
- Script plugins: each output stream is captured up to 8 MiB, where capture used to be unbounded. A cut stream ends on a character boundary, nothing is written into it, and the result says so in `stdout_truncated` / `stderr_truncated`. A script that times out, whose output was cut or could not be read completely is logged as a warning (`plugin.script.timed_out`, `plugin.script.output.truncated`, `plugin.script.output.read_failed`); a non-zero exit is logged at `debug` (`plugin.script.exited`). Events carry sizes and the exit code, never the output.
- The ClickHouse connect span records `server.address` as the host and `server.port` as the port; it used to record the configured URL, credentials included. `db.connection_string` is the URL without userinfo, query and fragment (was `****:****@host`); both are `[redacted-url]` when the URL cannot be read for certain.
- The agentic proxy logs a journal line it could not write (`agentic.proxy.journal.write_failed`) instead of dropping it silently, and logs request paths without the query string, cut at 256 characters.
- ClickHouse connection retries are logged without the credentials a client error may quote.
- CI: clippy denies `print_stdout`, `print_stderr` and `dbg_macro` in every crate, with commented `#[allow]`s where output is the product of a command; `scripts/check-log-messages.py` fails the build on an interpolated log message (also one computed into a `message` field), a missing or malformed event name, or a replaced field name in a converted crate, in every call form of the macros (`(`, `{`, `[`), and prints the crates it does not check yet on every run. It follows macros imported under another name (`use tracing::info as i;`), checks the names and fields of span macros and `#[instrument(..)]` attributes, and rejects an `error.message` built with a formatting macro.
- Tests: tests that asserted nothing, restated derives or duplicated another test were rewritten to assert observable behaviour (spans, metrics, requests, values) or removed, in the plugin, SSH, baseline, ClickHouse, Cypher, Kubernetes, net, agentic, intelligence, autopilot, authoring, cloud and exec crates. `tumult-test-utils` gained span and metric capture, a locking environment guard, and `fake_bin` / `write_executable`, which remove the "Text file busy" race from tests that write a stand-in program and spawn it. The policy is in `docs/guides/testing.md`; `scripts/check-test-hygiene.py` enforces the mechanical part in CI (tests without an assertion, ignores and skips without a reason, unexplained sleeps including renamed imports and thread sleeps under a paused clock, environment changes outside the guard, focused tests), with the offenders in crates not yet cleaned listed in `scripts/test-hygiene-allow.txt`.
- Tests, second pass (`tumult-cli`, `tumult-core`, `tumult-mcp`, `tumult-otel`): tests that only checked a command returned `Ok` now assert what it printed, through a test-only capture of the CLI's output macros (`crate::output::testing::capture`) or, for the binary, by running `tumult` and reading its streams; `tumult analyze` prints through those macros like every other command. Environment changes go through `EnvGuard`, the per-crate locks and guards are gone, sleeps that waited for something became waits on the condition, and the MCP tool-call spans and events are asserted with `capture_spans`. The allowlist shrank from 181 entries to 77.
- Lake schema v21 (entity events, `logs.event_name`, `logs.scope_attrs`) is additive and has no downgrade either; the same backup advice applies.
- Lake schema v20 has no downgrade: a lake opened by this release is not readable by older binaries. Take `tumult store backup` before upgrading; `docs/guides/dora-score.md` (Upgrading and rolling back) has the steps.
- **BREAKING** `GET /api/topology` node ids changed: a target is `sys:<environment>/<system>` (the id the Star Map uses) instead of `tgt:<name>`, and a target known only by `resilience.target.name` is `sys:-/<name>`. Clients that stored or matched `tgt:` ids must switch. The endpoint is now always bounded in time: without `range` it covers `7d`, and an unknown `range` is `400`.
- Every ranged endpoint accepts the same ranges (`24h`, `7d`, `14d`, `30d`) from one table, so `/api/experiments` and the others answer `30d` like the Star Map does. An unknown range is `400` everywhere.
- `GET /api/risks` and `GET /api/posture` keep a target tested in two environments as two coverage rows (keyed on target and environment); the Resilience page labels such rows `target (environment)`.
- `org.yaml`: an empty `targets` or `entities` glob is rejected when the file is loaded. Until now it was accepted and matched every name, so one empty entry assigned everything to that team. The Star Map and the score tree resolve owners through the same matcher.
- `docker/docker-compose.kronika.yml` takes its host ports from `KRONIKA_HOST_GRPC_PORT` and `KRONIKA_HOST_HTTP_PORT`, its container names from `KRONIKA_NAME_PREFIX` and its image tag from `KRONIKA_IMAGE` (defaults unchanged: 14317 and 14318, `tumult-kronika`, `tumult-kronika:latest`). `make demo-check` sets all four, so it no longer replaces the containers or retags the image of a Krönika demo that is already up, and it removes its own stack when it is interrupted. Two runs at once take turns on a lock file instead of removing each other's stack (`STARMAP_LOCK_WAIT`, 900 seconds by default), a missing `docker` is one message before anything runs, and a Star Map check that prints nothing or prints a failed line fails whatever its exit status.
- tumultd exits when either of its listeners (OTLP/gRPC or HTTP) fails, instead of staying up on the other one. Both addresses are bound before the writer, the run queue or any background task is started, so a taken address ends the daemon before it has reconciled a run or started anything (`gRPC server: bind <addr>` or `HTTP server: bind <addr>`). A listener that fails later still ends the daemon with that error, after the background tasks are stopped and the ingest writer has persisted what was queued; that wait is limited to 10 seconds, because a connection of the failed listener can hold the writer open.
- OpenTelemetry crates upgraded to the 0.33 line (`opentelemetry`, `opentelemetry_sdk`, `opentelemetry-otlp`, `opentelemetry-proto`, `opentelemetry-stdout`, `opentelemetry-appender-tracing`; `tracing-opentelemetry` 0.34). No API changes were needed.
- The schema DDL and views the lake embeds in Rust constants are formatted and linted with sqlfluff (`scripts/lint-embedded-sql.sh`, also in CI); index statements sit on one line and views alias tables explicitly. No semantic change.
- The ClickHouse backend keeps its pre-v16 `experiments` shape; objective verdicts and raw samples are DuckDB-lake only for now.

### Security

- Update dependencies with published advisories to patched releases: rustls 0.23.46, rustls-webpki 0.103.17, webpki-roots and webpki-root-certs 1.0.12, tokio 1.54, zstd 0.13.5 (zstd-safe 7.4, zstd-sys 2.1.3), rustix 1.1.6, crypto-bigint 0.7.11 and ctutils 0.4.8.
- russh 0.61 to 0.65 (RUSTSEC-2026-0492, RUSTSEC-2026-0495). The SSH client rejects a host certificate under every host-key policy; it never advertises host certificate algorithms, so plain host keys verify as before.
- duckdb-rs 1.10505 to 1.20000 with arrow and parquet 58 to 60, which drops the vulnerable `zip` 6 build dependency and `thrift` 0.17. The bundled DuckDB engine moves from 1.5 to 2.0.
- Web: `@sveltejs/kit` 3.1.1, `@sveltejs/adapter-static` 4.0.1, `eslint` 10.15.0 and `minimatch` 11.0.8 (override for `@typescript-eslint/typescript-estree`).
- Chaos Lab: `certifi` 2026.10.18 (PYSEC-2026-4320), `opentelemetry-api` 1.45.2 (CVE-2026-126360) and `eslint` 10.15.0 (drops the `minimatch` version in GHSA-g3hv-75wg-m249).
- `deny.toml` ignores RUSTSEC-2024-0449 (`unsafe-libyaml` unmaintained, no known vulnerability, no patched release) with a review date.

## [2.22.0] - 2026-10-09

### Security

- Enforce environment scopes consistently across evidence, runs, approvals and recurring execution. Scoped identities cannot access global metric reports or administer global exports, credentials or webhooks.
- Return redacted previews and bind approval/dispatch to the exact resolved execution inputs. Operator-owned destination bindings are required for scoped execution; unbound plans require T3 review, including caller-declared probes.
- Keep credential fingerprints private, return opaque preview tokens, and prevent rotated-secret validation errors from reaching run evidence or daemon logs.
- Prevent evidence contributors from verifying their own changes and reject stale approval decisions that conflict with active execution.
- Update TLS, HTTP/2 and web dependencies to patched releases; strip URL credentials from graph service labels.

### Fixed

- Baseline-only runs execute hypothesis probes without controls, faults, load or rollback. Failed probe processes cannot pass matching-output tolerances.
- Stop requests block paused/waiting actions and remain effective through validation, post sampling and completion. Durable start/approval writes must commit before execution.
- Restart cleanup survives repeated crashes, retains the original definition/parameters and refuses changed configuration. Failed cleanup remains visible and retryable.
- MCP uses the shared native/script/process provider executor; declared load is executed or fails before faults. CLI and MCP reserve writable journal output before execution.
- Process deadlines cover descendants holding output pipes open; journal publication syncs both contents and its directory entry.
- Script durations include execution. OTLP replies use protobuf and account for unsupported metric points.
- Archive publication includes late/tied data, schema changes and run/evidence provenance, with content checksums and atomic manifests. Historical queries cannot silently lose data through automatic retention.
- Reports distinguish unmapped clauses and unverified independence; scores preserve distinct targets/environments with the same experiment name.
- Manual drafts can be resumed, edited and submitted without duplication. Stale previews cannot authorize changed inputs.
- Kubernetes/systemd workspace configuration, daemon provider assets, installer failure handling and published quickstarts match tested behavior.
- Bundle DuckDB JSON and Parquet extensions so fresh installations do not download required database functionality at startup or during export. Offline regressions and host-compatible release-binary startup checks prevent cached extensions from hiding packaging failures.
- Daemon deployment templates disable unsupported retention, authenticate probes, use packaged metrics and provide writable workspace/temp storage. Binary archives include the native TCP proxy helper.

### Added

- Published daemon container with authenticated startup and database-persistence checks in the release workflow.
- Complete private database backup and verified restore to a new path. Portable evidence export remains a separate format that excludes credential tables.
- Browser journey regressions and CI gates for Prettier, ESLint, Python Black/Ruff, PostgreSQL SQLFluff and distribution contracts.

### Changed

- The web toolchain uses patched SvelteKit 3 and Vite 8 releases and requires Node 22.17 or later.
- **Upgrade actions:** automatic lake and run retention must be zero until archive-aware queries exist. Nonzero settings fail startup explicitly.
- Manifest v2 uses committed full-table snapshots. Preserve old archives and select a new archive directory; legacy-only history needs explicit reconciliation.
- Review the [execution binding](docs/guides/execution-bindings.md) and [data portability](docs/guides/data-portability.md) guides before upgrading. Restore is offline and never overwrites an existing database.
- Baseline-only is one observation round; integrated statistical baseline acquisition, automatic degradation classification and data-integrity verification are not claimed.

## [2.21.0] - 2026-08-06

**The GUI grows up, and Krönika becomes the analytics half for real.** The
web UI is now a full chaos console: author experiments in the browser from
the live fault catalog (catalog → wizard → validate → dry-run → run),
schedule them, wire signed webhooks, run GameDay campaigns, and halt
everything with a two-click kill switch — all under tiered approvals and a
hash-chained audit. Krönika's OTLP→DuckDB lake gains run-system backup,
retention, and daemon self-observability (`/metrics`, `/readyz`, deep
`/healthz`), plus verified Grafana and SigNoz reference stacks. A full
security, architecture, SRE and product review accompanied the work; every
finding shipped in this release.

### Added
- Website visual rework: the docs site gains a `tumult` color scheme for
  just-the-docs derived from the product UI palette
  (`web/src/lib/theme.css` — graphite chrome, blue accent), custom
  typography/spacing polish, and a reworked landing page that leads with
  the current platform — web-UI authoring, T0–T3 approvals and the stop-all
  kill switch, the Kronika lake, compliance evidence, and the 40-tool MCP
  surface — with eight current-SPA screenshots embedded from
  `docs/assets/`.
- Recaptured all thirteen `docs/assets/` screenshots on the current SPA
  (new nav: Author, GameDays, Events, Webhooks, Users, Schedules; Halt all
  on Runs) and added eight new captures: `author-catalog.png`,
  `author-new.png`, `runs-stop-all.png`, `schedules.png`, `events.png`,
  `webhooks.png`, `users.png`, `gamedays.png`. The platform walkthrough
  gains an "Operate the platform" section covering them, and the README
  screenshot table references the Author and Runs pages.
- Web UI `/users` admin page over the existing admin API (`/api/users*`):
  create users (generated one-time password shown once), change roles, edit
  environment scopes, reset passwords, disable/re-enable accounts; admin-only
  nav entry (everything shows in open local mode).
- `scripts/ui-authoring-check.sh`: curl-based smoke test for the web-UI
  authoring flow (SPA shell, non-empty catalog, scaffold, validate-and-
  register + dedup, dry-run, validation-error path, probe-as-action 400,
  and viewer-vs-operator RBAC), runnable against any running tumultd with
  env-overridable URL/token. The kronika compose stack mounts `plugins/`
  into tumultd with `TUMULT_PLUGIN_PATH` so the authoring catalog is
  populated there.
- `/author/new` authoring wizard in the web UI: a parameter form generated
  from the chosen catalog action's documented arguments (title, target,
  steady-state probe as command or HTTP URL), one-click TOON scaffolding
  via `POST /api/authoring/scaffold`, an editable TOON editor with a
  "Validate & register" step (Operator-gated server-side, content-hash
  deduped), and a handoff into the New Run launcher
  (`/runs/new?registry_id=…`). New `ActionParamForm` and `ToonEditor`
  components.
- `/author` page in the web UI: a browsable, searchable fault catalog
  (domains → actions/probes with their documented arguments) backed by
  `GET /api/authoring/catalog`, with an "Author" nav entry and an empty
  state that explains plugin discovery paths. Picking an action deep-links
  into the authoring wizard (`/author/new`).
- Web client plumbing for experiment authoring: typed wrappers in
  `web/src/lib/api.ts` for `GET /api/authoring/catalog`,
  `POST /api/authoring/scaffold`, and `POST /api/runs/validate`
  (`api.catalog` / `api.scaffold` / `api.validateToon`) with matching
  response types, and a `?registry_id=` deep link on the New Run page that
  preselects a registered definition — the handoff target for the upcoming
  in-UI authoring flow.
- Authoring REST endpoints in `tumult-api`: `GET /api/authoring/catalog`
  serves the live fault catalog from plugin discovery (domains → actions →
  documented args), and `POST /api/authoring/scaffold` generates validated
  experiment TOON from a catalog action and its arguments. Same code paths
  as the MCP `tumult_fault_catalog` / `tumult_scaffold_experiment` tools,
  exposed without an MCP hop so the web UI can author experiments
  in-process. Both are Viewer-level in the RBAC route table and persist
  nothing — registration stays behind Operator-level
  `POST /api/runs/validate`.
- Token management on the same page, backed by the new
  `GET /api/tokens` admin endpoint (newest first, owners' usernames, revoked
  included, never the hashes): list with active/expired/revoked status, mint
  (plaintext shown once, optional day-based expiry), revoke.
- `POST /api/users` now enforces the same ≥12-character minimum on a
  supplied password as the admin reset endpoint (400 otherwise).
- `POST /api/runs/dry-run` gains an additive `plan.scope` block for the
  blast-radius preview: the declared `blast_radius` note, the
  fault-injecting method steps with the provider identity and only the
  target-identifying arguments (container/host/selector/process/interface/
  pod/namespace), the guards (name, probe, `min_breaches`), and
  `max_concurrent_faults` — always present, nulls/empty when undeclared.
- Blast-radius preview in the web UI: a shared `ScopeSummary` component
  renders the scope block (note, targeted fault actions, guards,
  concurrency cap) on the `runs/new` dry-run panel — where the launch
  button reads "Start run — affects N target(s)" — and on the run detail
  page (resolved from the run's own definition and parameters).
- Global halt: `POST /api/runs/stop-all` (Operator) e-stops every active
  run — running experiments cancel at the next activity boundary and roll
  back, queued and approval-parked runs are cancelled before start — with
  the halting principal audited on each run's `stop_requested` event
  (including the previously unaudited cancel-before-start path). The Runs
  page gains a two-step arm/confirm "Halt all" kill switch.
- Scheduling core (schema v10): the `run_schedules` table plus the daemon's
  schedule scheduler — interval-based recurring runs fired through the
  normal run path (tier classification and approval gating preserved, so a
  scheduled production run still parks for approval) with actor
  `schedule:<name>`. Interval semantics (`interval_s`), not cron — the
  workspace has no cron parser; missed fires during downtime collapse into
  one, a full run queue retries next tick. `TUMULTD_SCHEDULE_TICK_S`
  (default 30s) sets the tick. CRUD API and UI follow separately.
- Schedule CRUD API: `GET /api/schedules` (Viewer, definition name joined),
  `POST /api/schedules` (Operator — interval bounds 60s–30d, name ≤100
  chars, registry id must resolve 404, definition must resolve with the
  supplied vars 400), `POST /api/schedules/{id}/enable` and
  `/api/schedules/{id}/delete` (Operator, 404 on unknown id). Schedules
  start enabled; creation records the principal.
- Web UI `/schedules` page: list with interval, next-fire countdown,
  last-run link, enabled badge and created-by; create form (registry
  picker, interval presets, env, optional JSON vars); enable/disable and
  arm/confirm delete. Operator-only nav entry.
- Event feed: `GET /api/events` (Viewer) — every run's audit events from
  the hash-chained `run_audit`, newest first, with `run_id` / `event`
  filters, a `before` cursor and a 200-row cap, hash-chain links included;
  plus the `/events` UI page polling every 5s with event-type filter
  chips. Environment scoping matches the run list.
- Webhooks (schema v11): admin-managed outbound run-event notifications.
  `/api/webhooks*` CRUD (Admin; the HMAC secret is returned exactly once
  at creation), a daemon dispatcher posting signed
  (`X-Tumult-Signature: sha256=<hmac-sha256>`) JSON per webhook cursor —
  fire-and-log with one retry, so a down receiver misses events rather
  than blocking runs — and a `/webhooks` admin page. SSRF policy: https
  only; http and loopback/private/link-local addresses need the explicit
  `TUMULTD_WEBHOOK_ALLOW_INSECURE=1` / `TUMULTD_WEBHOOK_ALLOW_LOCAL=1`
  opt-ins. `TUMULTD_WEBHOOK_TICK_S` (default 15s) sets the dispatch tick.
- GameDay registration (schema v12): `run_registry.kind` distinguishes
  gameday definitions from experiments. `POST /api/gamedays/validate`
  registers a campaign TOON plus its referenced experiment TOONs (each
  validated through the normal run pipeline and content-hash deduped as
  ordinary runnable definitions), storing the resolved
  path→registry-id envelope; `GET /api/gamedays` and
  `GET /api/gamedays/{id}` list campaigns and return the parsed plan
  (scoring, regulatory mapping, ordered steps). Campaign execution
  follows separately.
- GameDay execution: `POST /api/gamedays/{id}/runs` (Operator) starts a
  campaign as a parent run, and the daemon's gameday supervisor advances
  it through its experiments as sequential child runs
  (`runs.gameday_id`) — each step through the normal run path, so a gated
  experiment parks the campaign at an approval. The parent takes the
  campaign outcome: `failed` on any failed/orphaned child, else `passed`
  when the passed fraction meets `scoring.pass_threshold`, else
  `deviated`. `GET /api/runs?gameday_id=` lists a campaign's children.
  `TUMULTD_GAMEDAY_TICK_S` (default 15s) sets the supervisor tick. Shared
  k6 load and GameDayJournal ingest remain deferred.
- GameDay UI: `/gamedays` lists campaigns and registers new ones (campaign
  TOON + experiment TOON map); `/gamedays/{id}` shows the parsed plan
  (steps with compliance maps, regulatory mapping, scoring), launches
  campaigns (operator), and watches the newest campaign's children
  progress with per-step status badges.
- docs: two getting-started blog posts — `26-web-ui-getting-started.md`
  (the governance half: tumultd bootstrap, RBAC login, registry → approvals
  → run → e-stop → audit, the authoring wizard, schedules, GameDays,
  webhooks, events, users) and `27-kronika-getting-started.md` (the
  analytics half: OTLP ingest, the single-writer DuckDB lake, parquet
  export, semantic metrics, compliance reports, and Grafana/SigNoz
  alongside); blog index updated. `scripts/check-docs.py` now expects 27
  posts and validates that every post carries an `updated:` review date
  instead of one hardcoded editorial date.
- `scripts/ui-table-stakes-check.sh` (`make ui-check`): demo-check-style
  end-to-end smoke for the UI table-stakes track against a running
  tumultd — users + RBAC boundary, tokens, dry-run scope, global halt with
  audit actor, schedule CRUD plus a real scheduler fire, the events feed,
  a gameday campaign's first child, and a signed webhook delivery verified
  against a local receiver (HMAC-SHA256). Env-overridable
  (`TUMULTD_URL`, `SMOKE_ADMIN_TOKEN`), idempotent across reruns.
- Grafana full-stack reference implementation: `docker/docker-compose.grafana-full.yml`
  boots otelcol-contrib + Tempo + Mimir + Loki 3.x + Grafana (pinned
  versions, named volumes) wired to `collector/otel-collector-grafana.yaml`,
  with provisioned Tempo/Mimir/Loki datasources and a reference dashboard
  (`tumult-grafana-full.json`). How-to in `docs/guides/grafana-stack.md`,
  including the OTLP→Prometheus metric-name translation table verified
  live against Mimir.
- SigNoz bulk import: `scripts/signoz-bulk-import.sh` backfills spans from
  the Parquet lake straight into SigNoz's ClickHouse (`signoz_index_v3` plus
  the `traces_v3_resource` companion table, so the UI resolves services),
  bypassing the collector. Docker-exec and local `clickhouse-client`
  transports, `--dry-run` per-partition counts, and a file ledger for
  idempotent incremental re-runs (`signoz_index_v3` is a plain MergeTree —
  no engine-level dedup). How-to in `docs/guides/signoz-bulk-import.md`,
  with the full lake→SigNoz column mapping, verified live against the
  `signoz-standalone` ClickHouse.
- Daemon self-observability: `/healthz` now probes the writer channel and
  the lake store (a static "ok" before), joined by `/readyz` (schema
  version + supervisor heartbeat) and a Prometheus-text `/metrics`
  endpoint with counters for runs, webhook deliveries, schedule fires and
  active campaigns — all Viewer-gated like `/report`.
- Run retention: terminal runs and audit rows older than
  `TUMULTD_RUN_RETENTION_DAYS` (default 90) are swept every
  `TUMULTD_RUN_RETENTION_TICK_S` (default 3600s) — the `runs`/`run_audit`
  tables no longer grow monotonically.
- Run-system backup: lake export now covers `runs`, `run_audit`,
  `run_schedules`, `webhooks` (+ approvals and users), and
  `tumult store backup` opens the store read-only so it works against a
  live daemon instead of failing on the write lock.
- tumultd deploy artifacts: `deploy/systemd/tumultd.service` and
  `deploy/k8s/tumultd.yaml` (PVC, liveness → `/healthz`, readiness →
  `/readyz`, all `TUMULTD_*` knobs documented) — deploy/ previously only
  shipped tumult-mcp.

### Fixed
- `/author` catalog page crashed with Svelte `each_key_duplicate` whenever
  two mounted plugins exposed same-named actions in one domain (e.g.
  `tumult-db-mysql`/`tumult-db-postgres` `kill-connections`,
  `tumult-containers`/`tumult-pumba` `pause-container`) — the each-block now
  keys on `plugin::name`.
- docs: follow-up review pass — the scheduling guide now describes the
  shipped schedules feature (JSON API, web UI page, 60s interval floor,
  audited `schedule:<name>` runs, `TUMULTD_SCHEDULE_TICK_S`), QUICKSTART
  gains a "Choosing your path" section and the correct experiment-format
  link, README lists the current web UI pages and adds a "How Tumult
  differs" section, the demo contract is bumped to 2.21 and lists all 13
  demo experiments (the topo pair is also scoped out in `demo/README.md`),
  and `gamedays/` gets a README.
- Docs accuracy pass after a full user-journey audit: README badge and
  kronika "Try it" steps (`.env` is required now), real GameDay sample
  output in QUICKSTART, `trend`/`report`/`run`/`analyze`/`mcp serve`/
  `coverage-gaps` flag gaps in the CLI reference, missing
  `version`/`guards`/`blast_radius`/`max_concurrent_faults` fields in the
  experiment format guide, stale crate counts and unsafe-block claims on
  the website, and a Linux one-liner in the release notes.
- CLI help texts pointed at the old `~/.tumult/analytics.duckdb` default;
  they now say `~/.tumult/lake.duckdb` (and `TUMULT_LAKE_PATH`).
- `tumult validate` on a GameDay file now hints to use
  `tumult gameday run` instead of a bare unknown-field error.
- GameDay campaign launches are now atomic: the active-campaign check and
  the parent-run insert happen inside the same single-writer batch, so two
  concurrent launches can no longer both win the 409 race.
- Daemon restarts no longer destroy running GameDay campaigns: orphan
  reconciliation excludes campaign parents (they got a nonsense rollback
  of their JSON envelope before), and a restart-mid-campaign integration
  test proves the supervisor resumes them.
- Webhook delivery is reliable: per-endpoint dispatch isolation (a dead
  endpoint can no longer stall the dispatcher ~400s/tick), cross-tick
  exponential backoff (`TUMULTD_WEBHOOK_ENDPOINT_BUDGET_S`,
  `TUMULTD_WEBHOOK_MAX_ATTEMPTS`), and dead-lettering
  (`webhook_dead_letters`, schema v13) instead of silently advancing the
  cursor past failed deliveries.
- Stop-all no longer halts partially: it continues past per-run store
  errors and always returns 200 with a `{requested, stopped,
  skipped_terminal, failed}` summary.

### Changed
- `collector/otel-collector-grafana.yaml`: replaced the deprecated contrib
  `loki` exporter with `otlp_http` against Loki's native OTLP endpoint
  (`/otlp`), renamed exporter kinds to their current canonical names
  (`otlp_grpc`, `prometheus_remote_write`, `otlp_http`), dropped the
  no-op `tls.insecure` on the remote-write exporter, and added the
  `health_check` extension. Verified against otelcol-contrib 0.157.0.
- Large-file splits (the ~400-line convention): `tumult-api` (lib.rs,
  auth, and the 3,800-line integration suite), `tumultd` (main →
  serve/admin/reports/lake_jobs), `tumult-ingest` runs queue,
  `tumult-compliance` builders, `tumult-lake` (manual/store/lake/auth/
  approvals/runs), `tumult-cli` clap modules, and the two biggest web UI
  pages into components. Inline test modules moved out across
  `tumult-core`, `tumult-mcp`, `tumult-baseline` and `tumult-otel`. Pure
  code motion — no behaviour changes.
- `tumult-mcp` binary now uses clap like the other binaries (usage
  errors exit 2, `--help` on stdout, unknown flags rejected; adds
  `--token` and `--version` for parity with `tumult mcp serve`).
- `topology lineage`/`recommend` share one `TopologyFormat` enum with
  `topology map`; `mermaid` is rejected with a clear message outside
  `map`.
- `tumult-cypher` emits a `cypher.query` span with result attributes —
  no engine crate is uninstrumented anymore.
- Plugin input validation: `tumult-containers`, `tumult-kafka` and
  `tumult-process` scripts now source `plugins/lib/validate.sh` and fail
  fast on invalid input before any destructive command runs.
- Cohesion fixes: consistent `DuckDb` casing and prefixed error messages
  in `tumult-lake`, one help-text style across the CLI, documented
  env-var prefixes (`KRONIKA_*`/`TUMULTD_*`/`TUMULT_*`), telemetry naming
  conventions, store/lake glossary, and the `/healthz` vs `/health`
  probe-path difference.
- Scaffold/catalog orchestration now lives in `tumult-authoring` and is
  shared by the REST and MCP surfaces (which had diverged — the MCP tool
  now rejects probe-kind actions like the API); shared error helpers,
  registration dedup and tick-loop scaffolding extracted across
  `tumult-api`/`tumult-ingest`. Pure code motion beyond the probe-rule
  alignment.

### Security
- `POST /api/runs/dry-run` is Operator-gated: the resolved plan carries
  substituted `${secrets.*}` values (and a templated secret-file path was
  an arbitrary-file-read oracle) — Viewer tokens now get 403.
- Environment scopes are enforced on mutations, not just reads:
  `POST /api/runs`, `/api/schedules` and `/api/gamedays/{id}/runs` reject
  a caller-chosen `env` outside the principal's scopes with 403 (a
  staging-scoped operator could previously launch — but not see or stop —
  runs in production).
- `/report` is served behind the same auth middleware as `/api` — store
  analytics were reachable unauthenticated on hardened deployments.
- Bootstrap secrets have an entropy floor (`KRONIKA_BOOTSTRAP_TOKEN` ≥20
  chars after `kro_`, admin password ≥12), validated before any write.
- Changing or resetting a password now revokes that user's sessions and
  tokens in the same writer transaction.
- Webhook deliveries gain replay protection: an additive
  `X-Tumult-Timestamp` + `X-Tumult-Signature-V2` (HMAC over
  `{timestamp}.{body}`, ±5 min tolerance) — the original
  `X-Tumult-Signature` header is byte-for-byte unchanged, so existing
  receivers keep working.

## [2.20.0] - 2026-07-31

**Security hardening across the board, and one product everywhere.** A
full code and security review drove this release: every finding is either
fixed here or documented with a reason. All user-facing strings, the docs
and the website now present a single product — Tumult — in plainer
language.

### Added
- Optional TLS for `tumultd`: set `KRONIKA_TLS_CERT`/`KRONIKA_TLS_KEY`
  (PEM paths) to serve HTTPS on the API/UI listener and TLS on the gRPC
  ingest listener. Plaintext binds beyond loopback log a loud warning;
  the production deployment guide covers direct TLS and reverse-proxy
  setups.
- Login rate limiting: token bucket per IP+username on
  `POST /api/auth/login` (429 on bursts, failures audit-logged, a
  successful login resets the bucket).
- Optional `kro_` API-token expiry (`expires_at_ns`, store schema v9);
  expired tokens authenticate exactly like revoked ones.
- Environment scoping on reports: scoped users generate reports confined
  to their environments, and can only list/download artifacts whose
  recorded coverage lies within their scopes. Legacy artifacts without
  coverage metadata fail closed for scoped principals.
- Natural-language analytics hardening: a function allowlist in the SQL
  guard plus a locked-down reader (`enable_external_access=false`) —
  DuckDB file-read functions (`read_text`, `read_blob`, `glob`, …) are
  rejected, closing an env-secret exfiltration path.
- LLM prompt-input sanitisation in the agentic layer (bidi/zero-width/
  control characters stripped, length caps).
- `.env.example` for the demo stacks; the compose files fail fast with a
  clear message when required secrets are unset.
- A specific hint on the ask page when a question can't be answered
  within the user's environment scopes (HTTP 422).
- Open-auth mode (zero users) logs a prominent startup warning.

### Changed
- Environment scoping now enforced on every telemetry endpoint
  (overview, logs, traces, metrics, timeseries, topology, scores,
  reports) — scoped principals are fail-closed where data has no
  environment linkage.
- 5xx responses return generic bodies; internal error details are only
  logged server-side.
- OTLP ingest refuses to start on non-loopback binds without
  `KRONIKA_INGEST_TOKEN` (was warn-only).
- Unified outlier metric names onto the `tumult.*` convention
  (`baseline.*`, `script.*`, `resilience.agent.*` renamed — update custom
  dashboard queries).
- User-facing strings rebranded to Tumult: CLI help, web UI title and
  sidebar, report titles, and PDF/HTML metadata ("Generated by Tumult",
  "Source: Tumult").
- Docs and the tumult.rs landing page rewritten as one product, in
  plainer language; the site is restructured around the end-to-end
  platform story (define → run → store → explore → report → recommend).
- `anyhow` removed from library crates: `tumult-tui` (`TuiError`) and
  `tumult-intelligence` (`RecommendError`) now use `thiserror`.
- Serde derives completed on data-model types (`tumult-baseline`,
  `tumult-graph`, `tumult-query`) with round-trip tests.
- Library crates are `tracing`-only — the last `eprintln!` sites
  (`tumult-mcp`, `tumult-lake`, `tumult-ingest`) are converted.
- Doc comments backfilled to full coverage in `tumult-core`,
  `tumult-otel` and `tumult-mcp`.
- CI: the coverage workflow gates PRs at ≥ 90%; the dependabot metadata
  action is SHA-pinned; branch protection on `main` requires green CI
  (Check, Format, Clippy, Test, Security Audit, Cargo Deny, Coverage).
- SECURITY.md refreshed: supported versions, the honest deny.toml
  advisory-exception process, and deployment-security guidance.
- **MSRV raised to 1.92.0** (workspace, CI toolchains, Docker builder
  images, clippy `msrv`, README): `typst` 0.15.1 / `hayro` 0.7 / `krilla`
  0.8 require rustc 1.92, so 1.91.1 can no longer compile the workspace.
  Local, CI and container toolchains are aligned on 1.92.0.

### Fixed
- `tumultd` graceful shutdown no longer hangs: the lake export scheduler
  and the approval-TTL sweeper now honour a cancellation token and drop
  their ingest-writer handles before the drain (both held the writer
  channel open forever).
- The SSH connection pool survives a poisoned mutex instead of failing
  permanently.
- TOON round-trip tests added for `GameDayJournal` and `ResilienceScore`.
- CI: the Security Audit job now runs `cargo deny check advisories`
  instead of `rustsec/audit-check`, which does not read `deny.toml` and
  therefore re-reported advisories already ignored there with documented
  reasons (RUSTSEC-2026-0194, RUSTSEC-2026-0195). One source of truth for
  advisory exceptions.
- CI: the Web UI job runs `svelte-kit sync` before `svelte-check`, so a
  clean checkout (no `.svelte-kit/tsconfig.json` yet) type-checks.

### Security
- `docker-compose.kronika.yml` no longer commits demo credentials in
  production token format — required secrets come from the environment.
- The two `quick-xml` 0.38.4 advisories (RUSTSEC-2026-0194/-0195) remain
  ignored in `deny.toml` with justification: the whole typst → hayagriva
  → citationberg chain is at its latest release with no fix published,
  and the vulnerable reader paths are unreachable (trusted bundled
  templates only). Re-checked every dependency release.

## [2.19.0] - 2026-07-31

**The analytics platform lands in Tumult.** The daemon, OTLP ingestion,
DuckDB lake, compliance reports, query API and SvelteKit UI now ship as
first-class `tumult-*` crates. One store: telemetry, run state, manual
evidence and the journal-analytics family share a single DuckDB
(`~/.tumult/lake.duckdb`, schema v3→v7) behind a single writer, with
`tumult store import-legacy` importing databases from older installs. One
execution path: the CLI's provider
executor is shared (`tumult-exec`), so the daemon runs registered
definitions itself — validated by the same pipeline, e-stoppable,
crash-reconciled. One control plane: server-side auth with route-table
RBAC, and risk-tiered approval workflows with hash-pinned, quorum- and
TTL-bound decisions gate what the daemon dispatches. One surface: the
embedded web UI drives the whole loop from definition registry to
approval queue to compliance-grade R1/R2/R3 reports.

### Added
- **Daemon-run experiments**: tumultd now executes experiments itself, not
  just observes them. `POST /api/runs/validate` runs the CLI's exact
  parse/resolve/validate pipeline as a service and registers the definition
  (SHA-256 content-hash dedup, id `reg-<12 hex>`); `POST /api/runs/dry-run`
  returns the resolved execution plan without executing; `POST /api/runs`
  enqueues onto a bounded in-process queue (`TUMULTD_RUN_CONCURRENCY`,
  `TUMULTD_RUN_QUEUE_DEPTH`; 429 on overload — never silently queued);
  `POST /api/runs/{id}/stop` e-stops: a running experiment's cancellation
  token fires (the runner halts before the next activity and rollbacks
  unwind the fault), a still-queued run is cancelled before it starts;
  `GET /api/runs[/{id}]` expose run state plus the full audit trail. Every
  transition persists through the single-writer channel into schema v4's
  `run_registry` / `runs` / `run_audit`. At startup the daemon reconciles
  runs left active by a previous process lifetime (crash, `kill -9`):
  marked `orphaned`, rollbacks attempted via `run_orphan_rollback`, the
  outcome recorded in the audit trail — a killed daemon no longer leaves
  faults applied. A telemetry loopback exports the daemon's own spans to
  its own gRPC ingest, so daemon-run experiments land in the store and UI
  exactly like CLI runs (ADR-011).
- **Authentication and RBAC for the daemon API** (schema v6, ADR-012): once
  any real user exists, every `/api/*` route requires a session cookie or a
  `kro_`-prefixed bearer token. Browser sessions are opaque 256-bit ids
  stored only as sha256 (`HttpOnly; SameSite=Strict`, 12 h, `Secure` off
  loopback); passwords are argon2id at OWASP parameters; API tokens are
  hashed at rest, individually revocable, and stamp `last_used_at_ns`.
  Authorization is a middleware over a single route table — `viewer <
  operator < approver < admin`, unmatched routes fail closed to admin —
  plus optional per-user environment scopes that filter experiment and run
  visibility. `POST /api/auth/login|logout|change-password`, `GET /api/me`,
  and admin `GET|POST /api/users*` / `POST /api/tokens*` are new; the web
  UI gains a login page (with forced one-time-password change), a 401 →
  /login redirect, and a session user chip. Manual-evidence actors and
  run-audit events record the authenticated username; pre-auth free-text
  actors are attributed to a disabled `legacy` backfill user seeded by the
  migration (it never counts as configured auth, so upgraded stores do not
  lock themselves out). Until the first user exists the API behaves exactly
  as before. The MCP server shares the same `Role` enum from the new
  `tumult-auth` crate and now accepts `approver`/`admin` tokens.
- **Auth bootstrap + bind guard**: `tumultd create-admin` creates the first
  admin with a printed-once one-time password (`must_change` forces
  rotation at first login) while the daemon is stopped. Ported from the MCP
  server: a non-loopback HTTP bind with zero users and no
  `KRONIKA_BOOTSTRAP_ADMIN_PASSWORD` refuses to start; that env var (plus
  `KRONIKA_BOOTSTRAP_TOKEN`) is a loud demo/dev bootstrap path.
- **Authenticated OTLP ingest**: with `KRONIKA_INGEST_TOKEN` set, the
  `/v1/*` HTTP routes and gRPC export methods require
  `Authorization: Bearer <token>` (constant-time compare; `/healthz` stays
  open); an unauthenticated non-loopback ingest bind warns at startup.
  Clients send the token via the standard `OTEL_EXPORTER_OTLP_HEADERS`
  (tumult-otel now attaches it as gRPC metadata), and `tumult run` sends
  `TUMULT_DAEMON_TOKEN` on the journal POST to the daemon.
- **UI execution — the Run page**: the web UI can now drive daemon-run
  experiments end to end. `/runs` lists runs with state badges, timing and
  rollback indicators; `/runs/new` picks a validated definition from the new
  `GET /api/registry[/{id}]` endpoints, renders a parameter form from the
  definition's `${var}` placeholders, previews the resolved plan via
  `POST /api/runs/dry-run`, and starts the run; `/runs/[id]` polls live
  state, shows the audit trail with the authenticated actor, embeds the
  telemetry waterfall as spans land via the OTLP loopback, and carries the
  two-step e-stop (`POST /api/runs/{id}/stop`) with rollback status. Start
  and stop are role-aware (viewer is read-only); `POST /api/runs/validate`
  now records the principal as `registered_by`. The `pending_approval`
  state badge is wired for the approval flow below.
- **Approval workflows and hash pinning** (schema v7, ADR-013): every
  `POST /api/runs` now classifies the resolved definition into a risk tier
  at request time — T0 (pre-approved catalog hash or probe-only) enqueues
  directly; T1 (standard), T2 (staging-class env or destructive-named
  fault) and T3 (production-class env, faults without rollback, or more
  than one fault kind) park in `pending_approval`. Approvals carry a
  canonical pin (SHA-256 over the resolution inputs — definition TOON,
  params, env, target) that is re-verified at dispatch, so edited content
  refuses to run even when fully approved; they expire (T1 72h / T2 24h /
  T3 4h, swept to terminal `expired`) and are single-use. Segregation of
  duties is enforced by the writer (approver ≠ requester, one decision per
  approver). T3 approvals re-run the tumult-autopilot gate in-process
  against current ambient facts (`KRONIKA_AUTOPILOT_POLICY`; fail-closed
  when unset) — a gate Veto can never be approved past. Break-glass
  (admin, mandatory ≥10-char justification) bypasses quorum and TTL but
  never the pin, and opens a retrospective manual-evidence draft as
  compliance debt. `run_audit` events are now hash-chained per run
  (`verify_run_audit_chain` detects tampering) and record the
  authenticated actor. New endpoints: `GET /api/approvals` (viewer),
  `POST /api/runs/{id}/approve|reject` (approver), `POST
  /api/runs/{id}/break-glass` (admin); run detail carries the full
  approval chain. The R2 evidence pack gains an "Approval chain (change
  management)" section (SOC 2 CC8.1), and the web UI gains an `/approvals`
  queue page, the approval chain on run detail, and an admin break-glass
  control. Invalid definitions now fail `POST /api/runs` with 400 at
  request time instead of failing the run at dispatch.
- **tumult-exec**: new crate — the CLI's provider executor
  (`ProviderExecutor` + the native plugin registry) extracted so the daemon
  and the CLI share one execution path.
- **Daemon-first journal ingest**: with `TUMULT_DAEMON_URL` set, `tumult run`
  POSTs the journal to the daemon's new `POST /api/import/journal` endpoint,
  which rides the single-writer channel (`Writer::ingest_journal`) instead of
  losing to the daemon's store lock. Falls back to the direct store write
  only when the daemon gives no HTTP response at all.
- **Lake export + retention for the analytics family**: `experiments`,
  `activity_results` and `load_results` export incrementally on
  `started_at_ns` with the telemetry watermark guard; the `autopilot_*`
  history, `graph_nodes`/`graph_edges` and the `agentic_*` tables export as
  fingerprint-gated full snapshots. Retention purges `autopilot_*` rows only
  while the current fingerprint matches the last export (proving every row
  is in the lake); graph, agentic, manual and audit tables stay exempt.
- **`tumult store import-legacy`**: imports databases from older installs
  (an old `tumult-analytics` store and/or a lake from the earlier analytics
  crates, via `--analytics-db` / `--kronika-db`) into the current store.
  Idempotent natural-key dedupe; older schemas missing later columns import
  via column intersection.
- **tumult-query**: new crate holding the read-side domain queries over the
  unified store (`graph_query`/`graph_neighbors`/`tested_action_names`,
  topology edge/node readbacks + `NodeAttrs`, autopilot status/class-history/
  budget/cooldown reads) as free functions over `&tumult_lake::AnalyticsStore`.
  Writes stay on the store; the TUI and MCP server re-point to `tumult-query`.
- **tumultd daemon + web UI**: the kronikad HTTP daemon is now the `tumultd`
  workspace member, embedding the SvelteKit SPA from `web/` (built with
  `cd web && npm ci && npm run build` — the binary requires `web/build/` at
  compile time).
- **New analytics crates**: `tumult-otlp`, `tumult-lake`, `tumult-ingest`,
  `tumult-metrics`, `tumult-report`, `tumult-compliance`, `tumult-api`
  (renamed from `kronika-*`), plus `tumult-intelligence` gains the
  kronika-ai `llm` and `sql_guard` modules.
- **Demo stack**: `docker/Dockerfile.tumultd` (multi-stage: web build →
  release build → slim runtime) and `docker/docker-compose.kronika.yml`
  (tumultd + experiment-suite seed + report export); the dev collector pair
  moved to `docker/docker-compose.kronika-collector.yml` +
  `docker/otel-collector-kronika.yaml`. The old `kronika-demo` binary and the
  `docker/kronika-legacy-staging/` scaffold are removed.
- **CI**: new `web` job (`npm ci`, `svelte-check`, `npm run build`); check,
  clippy, test and doc jobs now build `web/` before compiling, since tumultd
  embeds the UI.
- **Release**: `release.yml` builds and publishes `tumultd` tarballs
  alongside `tumult-cli` for all targets.

### Changed
- **One DuckDB store**: `tumult-analytics` is replaced by `tumult-lake`
  (schema v3: telemetry + manual evidence + the journal-analytics family —
  experiments, agentic, autopilot, ChaosGraph — in one database file behind
  one writer). The unified store lives at `~/.tumult/lake.duckdb`
  (`TUMULT_LAKE_PATH` override; `TUMULT_ANALYTICS_PATH` and `KRONIKA_DB`
  remain as deprecated aliases for one release). Import existing stores with
  `tumult store import-legacy`.
- Clippy pedantic stays enabled workspace-wide; the new analytics
  crates carry a documented, scoped `#![allow(clippy::pedantic)]` at their
  crate roots (183 pre-existing warnings, intentionally not churned).
- Store schema is now v5: v3 unified telemetry + analytics in one file;
  v4 added the daemon-run tables (`run_registry`, `runs`, `run_audit`);
  v5 rebuilds them without primary keys or secondary indexes — a daemon
  killed mid-write (SIGKILL) can return with DuckDB's ART indexes desynced
  after WAL replay, making every UPDATE fail fatally and poisoning the
  store exactly when orphan reconciliation must write (found by the live
  kill -9 proof). The v4→v5 migration copies data via table scans, which
  never touch the desynced indexes. Orphan reconciliation also changed:
  rollback is now attempted even when the state/audit writes fail — fault
  cleanup is never skipped because the store is degraded.

## [2.18.0] - 2026-07-28

Full OTLP observability: all three signals (traces, metrics, logs) now
export, and every experiment operation is measured and traceable end to end.

### Added
- **OTLP logs pipeline**: `init_logger_provider` builds a batch OTLP/gRPC
  `SdkLoggerProvider`; every tracing event is mirrored to the collector via
  an `OpenTelemetryTracingBridge` layer, stamped with the active trace/span
  ids. `TumultTelemetry::shutdown` flushes and closes it with the other
  providers.
- **Runner metrics wiring**: experiments record `tumult.experiments.total` +
  `tumult.experiment.duration` on every exit (completed, aborted,
  interrupted); actions, probes, and rollbacks record counters + duration
  histograms (`tumult.actions/probes/rollbacks.total`,
  `tumult.action/probe.duration`, `tumult.plugin.errors.total`) tagged with
  plugin and activity name.
- **Sampling spans**: during/post-phase probe sampling now emits
  `resilience.probe` spans parented into the experiment trace tree (the
  detached sampler thread receives the run context explicitly), and samples
  carry real trace/span ids instead of empty placeholders.
- **docker/signoz tooling**: new `Tumult — Operations Logs & Traces`
  dashboard, `import-dashboards.sh` (v2 login, credential-free), and a
  README so anyone cloning can stand up the same observability stack.

### Changed
- Metric names standardized to dot-style (`tumult.experiments.total` etc.)
  to match the shipped SigNoz dashboards; analytics store gauges renamed to
  `resilience.store.*`; dashboard attribute mismatches fixed (`ssh.host`,
  baseline panel query types).
- The MCP server telemetry init now relies on the always-stderr fmt layer —
  no configuration needed to keep the stdio protocol stream clean.

## [2.17.0] - 2026-07-23

A full-platform review (code, docs, blog, website) drove this release:
execution robustness for the fault path, wiring for model features that
parsed but never executed, security hardening of the MCP surface, and a
truthfulness sweep across every published number and example.

### Added
- **Script provider dispatch**: experiments can now execute bundled script
  plugins directly — `provider: { type: script, plugin, function, arguments,
  timeout_s }`. Previously the 11 script plugins were discoverable via
  `tumult discover` but had no run path. `examples/dns-redirect-chaos.toon`
  validates and runs again. Timeout kills the whole process group.
- **`configuration:` / `secrets:` are live**: values resolve before
  templating, substitute as `${config.name}` / `${secrets.group.key}`, and
  inject as `TUMULT_CONFIG_*` / `TUMULT_SECRET_*` env into process and
  script providers (CLI run, GameDay, and MCP paths). Secrets are never
  journaled — covered by a dedicated no-leak test.
- **Declared `controls:` execute**: `cmd_run`, GameDay, and the MCP
  experiment/gameday tools register declared controls at lifecycle events
  (previously an empty registry). Event identity arrives as
  `TUMULT_CONTROL_EVENT` / `TUMULT_CONTROL_ACTIVITY`.
- **OpenTelemetry metrics actually export**: `init_meter_provider` builds a
  real OTLP `SdkMeterProvider`; every counter/gauge/histogram in the
  workspace previously recorded into the noop global meter. The `tumult-mcp`
  binary now initializes telemetry (traces + metrics) with graceful
  degradation and shutdown on all exit paths.
- `tumult export --format arrow` (Arrow IPC; the library exporter existed
  but was unreachable from the CLI).
- `tumult run --force`: the CLI refuses to overwrite an existing journal
  unless forced.
- **MCP HTTP auth**: `Authorization: Bearer` headers are honored via the
  SDK auth middleware (`_meta.authorization` still preferred when both are
  present); `tools/list` requires a valid token when auth is configured;
  per-session rate limiting (`TUMULT_MCP_RATE_LIMIT_RPS` / `_BURST`).
- **Autopilot**: approvals re-run the full gate against current state before
  executing (no stale approvals); a server-wide enactment lock makes the
  `ambient.no_concurrent_experiment` veto real across autopilot and
  experiment/gameday enact paths.
- **Kubernetes**: five functions registered that were implemented but
  undispatchable — `drain_node` (now via the Eviction API, honoring
  PodDisruptionBudgets), `apply_network_policy`, `delete_network_policy`,
  `service_has_endpoints`, `count_pods_in_phase`.
- Rollback scripts: `partition-host-rollback`, `partition-broker-rollback`,
  and `redirect-dns-rollback` are declared in their manifests. Discovery:
  16 plugins, 91 actions.
- Templates: `$${...}` escapes a literal `${...}`; missing-variable errors
  list every missing name.
- CI: a `cargo-deny` job; `check-docs.py` now guards homepage stats,
  cli-reference counts, and blog tool-count claims against staleness.

### Changed
- **Rollbacks run on failure**: the default `on-deviation` strategy now also
  rolls back when a run fails after a fault was injected (previously a
  `Failed` status skipped cleanup on the default path).
- **SIGINT mid-method ends as `Interrupted` with a non-zero exit** — an
  interrupted run can no longer be reported `Completed` (exit 0).
- `tumult analyze` opens the store read-only everywhere, enforces
  SELECT/WITH-only queries, and binds `experiment_id` as a parameter.
- Baselines compute statistics **per probe** instead of pooling
  heterogeneous probes into one bound; sample standard deviation (N−1);
  coefficient of variation uses the absolute mean.
- **Four destructive-annotated MCP tools**: `tumult_run_experiment`,
  `tumult_gameday_run`, and now also `tumult_autopilot_run` /
  `tumult_autopilot_respond` (both can enact fault injection).
- Cloud executors use HTTP clients with connect/request timeouts; AWS
  missing-credential errors no longer mention an instance profile that is
  never queried.
- SSH `command_timeout` is a total deadline (was per-message idle); the
  session pool key includes auth identity and host-key policy.
- Log output moves to stderr, keeping the MCP stdio JSON-RPC stream clean.
- Viewer-role MCP tools ignore `store_path` overrides and always use the
  configured store; autopilot policy parse errors no longer echo file
  content to callers.
- Windows `cpu_stress` clamps absurd worker counts with a warning.
- Plugin discovery tolerates bad paths/manifests per-path and warns on
  shadowing instead of aborting or silently defaulting.
- `parse_duration_str` errors on unparseable input instead of silently
  falling back to 30s/1m/1h.

### Fixed
- **False timeouts on chatty activities**: the CLI, plugin, and MCP process
  executors now drain stdout/stderr concurrently while waiting (bounded,
  with truncation notes) and kill the whole process group on timeout — a
  >64 KiB output no longer deadlocks into a spurious timeout, and
  grandchildren (e.g. `stress-ng`) no longer survive a kill.
- **FaultGate deadlock**: the concurrency slot is an RAII guard (a provider
  panic can no longer wedge gated threads); `max_concurrent_faults: 0` is
  rejected at validation.
- **Foreground provider panics are contained**: the run records the failure,
  writes the journal, and proceeds to rollback instead of unwinding out of
  the CLI. Control handlers are contained at the emit boundary.
- GameDay runs stop the shared load process on every exit path, retain
  completed experiment journals on error, validate experiments, and honor
  SIGINT; `k6` stop is time-bounded.
- Telemetry shutdown runs on all CLI exit paths (spans were lost exactly on
  failed runs); background activities share the run's trace id.
- Analytics ingest is transactional (a mid-ingest failure can no longer
  poison dedup); `AnalyticsStore::default_path` and retention math return
  errors instead of panicking.
- ClickHouse purge reports honest counts (`mutations_sync`) and all ad-hoc
  queries carry timeouts; Cypher clamps row caps and rejects queries over an
  expansion-step budget.
- net-proxy: rollback verifies the pidfile process is really
  `tumult-net-proxyd` before killing (PID-reuse safe), spawn checks
  bind/readiness, and `listen == upstream` loops are rejected.
- Kubernetes in-pod injection validates `iface`/`image` arguments;
  first-pod-match targeting now reports how many pods matched.
- MCP: the process executor kills children on timeout and bounds captured
  output; the concurrency semaphore is acquired after auth; the health
  server bounds connections; agent prompts are passed via stdin, not argv
  (no longer visible in `ps`).
- Script plugins: pumba/netem and loadtest drivers quote and validate
  arguments; kafka `kill-broker` no longer aborts on unset optional
  variables; redis actions validate durations; deleted the undeclared,
  data-destructive kafka `fill-disk` script.
- Kubernetes pod drain honors PodDisruptionBudgets (Eviction API instead of
  direct deletion).
- Docs/truthfulness sweep: `cli-reference.md` matches the 40-tool/30-schema
  server and current flags; QUICKSTART's MCP docker command includes the
  required token; homepage stats bar no longer contradicts itself;
  `docs/index-old.md` (stale homepage with broken install steps) removed
  from the site; topology/autopilot guides appear in navigation; blog posts
  01–05, 07–10, 12, 14, 16 corrected (all embedded experiment examples now
  pass `tumult validate`); testprotocol inventory refreshed.

### Security
- MCP SQL validation rejects DuckDB filesystem/extension table functions
  (`read_text`, `read_csv`, `glob`, …) — a select-only query can no longer
  read arbitrary host files.
- Cloud credentials use `Zeroizing` with redacted `Debug`.
- `docs/security-assessment.md` gained a prompt-injection section covering
  the recommend → generate → run chain and required operator checkpoints.
- `deny.toml` now carries the documented RUSTSEC-2026-0002 (`lru::IterMut`)
  exception the 2.16.1 notes described; Tumult does not call the affected
  API.

### Removed
- `--load jmeter` (it silently ran k6) and the jmeter loadtest drivers.
- `serve.out` runtime log from the repository root.

## [2.16.1] - 2026-07-22

### Changed
- Raised the minimum supported Rust version to 1.91.1 and aligned local,
  container, CI, and release builds on that requirement.
- Reworked the README, guides, and blog index around the current 2.16 feature
  set and replaced unsupported readiness and competitor claims with scoped,
  verifiable language.
- Release publication now requires successful binary builds, both container
  images, and image smoke tests before a GitHub Release is created.

### Fixed
- Restored clean rustfmt, Clippy, rustdoc, and unused-dependency gates on the
  main branch.
- Fixed the 2.16.0 container build failure caused by Rust 1.89 being older than
  the resolved Grafeo dependency's Rust 1.91.1 requirement.
- Corrected stale README counts, the incomplete 40-tool MCP reference, blog
  index gaps, and the 2.16 autopilot gate count.

### Security
- Updated the dependency lockfile to patched releases for the `quick-xml`,
  `quinn-proto`, `crossbeam-epoch`, `anyhow`, and `rand` advisories reported by
  the 2.16.0 security audit.
- Documented temporary `cargo-deny` exceptions for unmaintained transitive
  crates and the `lru::IterMut` advisory; Tumult does not call the affected
  iterator API.
- Removed unused dependencies from the demo control panel and cloud executor.

## [2.16.0] - 2026-07-07

### Added
- **Dynamic guard-telemetry pre-flight**: before enacting, the autopilot
  executes the playbook's guard probe once and evaluates its tolerance — a
  guard that cannot observe the blast downgrades the decision (previously a
  static has-guard check). Addresses the top reported failure mode of
  autonomous chaos: stop conditions bound to dead telemetry.
- **Target enrollment** (structural consent): `require_enrollment` +
  `enrolled_services` in the autopilot policy; un-enrolled targets are
  vetoed by the new hard rule `target.enrolled` (gate is now 14 rules).
- **Change-event triggers**: `tumult autopilot notify-change` (+ MCP
  `tumult_autopilot_notify`, tools now 40) records deploy/config changes in
  an insert-only table; the next pass carries `change_event`-triggered
  revalidation candidates for affected services (change-triggered evidence
  invalidation, not just time-triggered).
- **OTel-derived criticality**: the recommender weighs services by observed
  span rates from `TUMULT_CRITICALITY_FILE` (unit-agnostic relative rates;
  absent data is neutral). The demo extracts real rates from its SigNoz
  ClickHouse in one documented command.
- **Kubernetes service discovery**: `tumult topology discover-k8s` lists
  cluster Services (tier/owner from labels) and emits a *proposed* topology
  TOML for human review — `depends_on` intentionally left empty; discovery
  feeds the reviewed file, never the graph. Unit-tested against a fake
  apiserver (not runnable in the docker demo, by design).
- Demo proof 5 (blind-guard downgrade, enrollment veto, change-event
  decision, criticality-weighted recommendation); release gate: three
  consecutive clean 16-proof suite runs.

## [2.15.0] - 2026-07-07

### Added
- **Autopilot: policy-gated autonomous fault injection.** The deterministic
  recommender proposes, a validator rejects experiments that cannot falsify
  anything, and a 13-rule safety gate (fixed evaluation order, full rule
  trace recorded) decides enact / downgrade / propose / veto. Decisions are
  persisted — with the sha256 of the policy that produced them — *before*
  anything runs. New crate `tumult-autopilot` (pure decision logic + a
  10-scenario replay corpus as gate regression tests).
- **Earned autonomy**: fault classes start propose-only and graduate to
  auto-enact on a clean-run track record (policy thresholds); vetoes and
  failed recoveries reset the ladder. Explicit `[[autopilot.pretrusted]]`
  is the only shortcut.
- **Decision store**: two insert-only DuckDB tables
  (`autopilot_decisions`, `autopilot_events`, schema v4) with no
  update/delete surface, Parquet export (`tumult autopilot export`), and
  ChaosGraph lineage (`recommendation` nodes, `enacted` edges) — "why did
  this run?" is one graph or Cypher query, for vetoed decisions too.
- CLI `tumult autopilot once|status|approve|deny|export`; four new MCP
  tools (35 → 39): `tumult_autopilot_run`, `_status`, `_respond`, `_export`.
- Demo proof 4: pretrusted enact, `ambient.no_open_deviation` vetoes,
  cooldown downgrade, human denial as feedback, lineage + Parquet — all
  asserted. Release gate: three consecutive clean 12-proof suite runs.
- Docs: autopilot guide + blog post with the real gate transcripts.

## [2.14.1] - 2026-07-07

### Fixed
- `resolve_citation` now matches control ids on their alphanumeric skeleton
  (case, whitespace, dots and dashes ignored; parentheses preserved so NIS2
  `Art. 21(2)(b)` and `(c)` stay distinct) and tolerates a redundant
  framework prefix — hand-written ids like `DORA-Art25` or `art25` resolve
  instead of silently producing zero compliance edges.
- Gameday requirement ids canonicalized to citation style (`Art. 24`); the
  committed gameday journal artifact is left untouched as a historical
  record.

## [2.14.0] - 2026-07-07

### Added
- **Service topology & compliance lineage.** Declare your service topology in
  TOML (`tumult topology import`); ChaosGraph gains `depends_on` (service →
  service) and `caused_by` (deviation → fault) relations. The lineage matrix
  computes evidenced / broken / untested per (compliance article, service),
  with conservative fault attribution (failed action → its fault; guard halt
  with a single injected fault → that fault; ambiguity stays unattributed).
- **Topology map** (`tumult topology map`): text, Mermaid and JSON renderings
  with break causes and injection recommendations marked on the map.
- **Injection recommender** (`tumult topology recommend`): deterministic,
  explainable ranking of (service, action, control) — compliance state ×
  citation strength × topology criticality × break proximity × novelty, one
  human-readable reason per factor.
- **Five new MCP tools** (30 → 35): `tumult_topology_import` (Operator),
  `tumult_topology_map`, `tumult_compliance_lineage`,
  `tumult_recommend_injection`, and `tumult_chaosgraph_cypher` — arbitrary
  read-only openCypher over the whole graph via a per-call in-memory engine
  (new `tumult-cypher` crate on GrafeoDB; DuckDB remains the only source of
  truth).
- Deviation nodes now carry halt detail (guard, observed value, safe
  condition) and failing action names.
- Demo: topology document, DORA/NIS2 regulatory mappings on the demo
  experiments, a recommended-run experiment, and `make demo-topology` — three
  scripted proof runs (green lineage / break + attribution / recommend →
  close the gap) captured under `demo/proof/topology/`.

### Changed
- CLI `tumult run` auto-ingest now passes the experiment definition through,
  so CLI runs produce full-fidelity graph rows (services, plugin-keyed
  faults) — previously journal-only.
- Run ingestion merges service-node attrs instead of replacing them, so
  declared topology metadata survives experiment runs.
- `AnalyticsStore::default_path()` honors `TUMULT_ANALYTICS_PATH`.

## [2.13.1] - 2026-07-05

### Changed
- Internal refactor: split the largest modules into cohesive submodules for
  maintainability (MCP tool dispatch by tool family, compliance by concern,
  resource/schema handlers, the demo control-panel). Behavior-preserving — no
  functional change; all tests + clippy green.

## [2.13.0] - 2026-07-05

### Added
- **`tumult tui` (alias `dashboard`) — an interactive analytics TUI** over the
  embedded DuckDB store, opened **read-only** so it coexists with a running MCP
  server / concurrent ingest. Keyboard-driven, tabbed (Experiments / Analytics /
  ChaosGraph / Compliance). The headline is **historical browsing**: the full
  experiment history in chronological order — sortable, filterable, drill into any
  run's activity-duration waterfall + deviations, mark-and-compare runs, and trend
  sparklines (success-rate / duration / resilience over the sequence). A
  **live/paused** auto-refresh surfaces newly-completed experiments in real time.
  New `tumult-tui` crate; ratatui/crossterm. `tumult tui [--store <path>]
  [--refresh-secs <n>]`.

## [2.12.1] - 2026-07-05

Docs: Windows fault injection writeup — blog post ("Windows Chaos, For Real")
and a Windows Faults guide (the 3 tumult-windows faults, the winfault binary,
cross-compilation, and the live Windows 11 guest validation), plus a README
Windows-native faults highlight and blog/guide index entries.

## [2.12.0] - 2026-07-04

Windows-native fault injection — the one fault domain no open-source competitor
offers, and validated live against a real Windows 11 guest (not shipped blind).

Added:
- `tumult-windows` native plugin (5th native executor) with 3 faults:
  - `process_kill` — terminate a process by image name or PID (taskkill /F).
  - `cpu_stress` — saturate CPU with N worker threads for a duration.
  - `network_blackhole` — block a port/host via the Windows firewall (netsh),
    with a rollback that removes the rule.
- Standalone `winfault` binary for in-guest execution; cross-compiles cleanly to
  `x86_64-pc-windows-gnu` (no DuckDB dependency).
- `tumult discover` now lists `tumult-windows` and its 3 functions
  (19 crates, 16 plugins = 11 script + 5 native, 85 actions).

Validated live in a Windows 11 guest (WinBoat/dockur, driven over RDP):
process_kill killed a running notepad and confirmed it gone; cpu_stress drove
guest CPU from ~3% baseline to a sustained ~50% (1 worker on 2 cores) and
recovered; network_blackhole added a firewall block rule, verified it via netsh,
and rolled it back. Command construction is unit-tested on Linux (24 tests).
## [2.11.0] - 2026-07-04

A real, role-aware Web UI — the control panel becomes a deployable product, not a
demo-only page, and it enforces the same RBAC tiers as the server.

Added:
- `tumult_whoami` MCP tool (read-only): returns the caller's resolved role
  (`{role, authenticated}`), so a UI/client can adapt to its permissions. Tool
  count 29 -> 30.
- Web UI app shell: a left-nav layout (Overview / Author / Run / Analytics /
  Compliance / ChaosGraph) replacing the single-scroll demo page; every existing
  card preserved. Theme-aware, responsive.
- Role-aware rendering: the UI calls `tumult_whoami` on load and shows a role
  badge; a **viewer** gets the Run/inject section locked (read-only banner,
  disabled operator controls) while keeping Author-preview/Analytics/Compliance/
  ChaosGraph; an **operator** gets everything. Defense in depth — the JS gates
  actions and the server enforces regardless. Whoami failure assumes least
  privilege (viewer).
- Product decoupling: neutral `TUMULT_UI_*` env vars (with `DEMO_*`/legacy
  fallbacks so the demo is unchanged) let the same UI run against any tumult-mcp;
  `demo/control-panel/README.md` documents standalone deployment (env table,
  viewer/operator behavior, Compose + k8s snippets).
## [2.10.0] - 2026-07-04

Role-based access control on the MCP server — the safety control that answers
"who may fire chaos in production", and the natural follow-on to 2.9's
secure-by-default work.

Added:
- **2-role RBAC (viewer / operator)** on the MCP server. `viewer` may call
  read-only tools (analyze, query, chaosgraph, compliance, discover, catalog,
  scaffold, …); `operator` may call everything, including fault injection,
  container kill/pause, and running experiments. Fail-closed (default-deny):
  an unknown or unmapped token is rejected, never elevated.
- Token → role mapping from a TOML auth config (`--auth-config <path>` /
  `TUMULT_MCP_AUTH_CONFIG`, default `~/.tumult/mcp-auth.toml`):
  `[[tokens]] token = "…" role = "viewer"|"operator"`. Tokens are compared in
  constant time. A malformed config aborts startup rather than running open.
- Tools are classified by their `read_only_hint`; a test cross-checks the role
  table against every tool's hint so the two can never silently diverge
  (23 viewer, 6 operator).

Changed:
- Backward-compatible: with no config file, the existing single
  `TUMULT_MCP_TOKEN` maps to `operator`, so current deployments are unchanged.
- The secure-by-default bind guard now refuses a non-loopback HTTP bind unless
  auth is configured (a config file OR a token).
- Docs (production-deployment §Security, README) describe the 2-role model,
  config format, priority order, and rotation.
## [2.9.0] - 2026-07-04

Authoring ergonomics + production-readiness: pick a fault and get a validated
experiment in seconds, and run the server safely in production.

Added:
- `tumult-authoring` crate: a fault catalog derived live from the plugin set (so
  it never drifts from the real actions), an experiment builder that emits
  validated TOON, and 10 curated starter templates.
- CLI: interactive `tumult new` (domain -> fault -> args -> target -> probe ->
  validated .toon), `tumult new --from <template> [--set k=v]`, `tumult templates`.
- MCP: `tumult_fault_catalog` + `tumult_scaffold_experiment` tools (both read-only);
  the demo control panel gains a "New experiment" fault-picker card driving them.
- Production deployment: `deploy/systemd/tumult-mcp.service` (hardened unit),
  `deploy/k8s/tumult-mcp.yaml` (Deployment/Service/PVC/Secret), and
  `docs/guides/production-deployment.md` (security, TLS, store model, backup, BYO
  collector, blast-radius).

Security (production):
- Secure-by-default MCP serve: binds `127.0.0.1` by default and REFUSES to serve
  HTTP on a non-loopback address without `TUMULT_MCP_TOKEN`. The shipped image no
  longer exposes tools unauthenticated on 0.0.0.0. Replaced the dead
  `mcp_bind_address` with an enforced `host_is_loopback` guard. The demo passes
  `--host 0.0.0.0` explicitly (it sets a token).

Changed:
- `chaosgraph_coverage_gaps` derives read-only by default (coexists with a running
  server); persisting the gap sub-graph is opt-in via `--refresh` (CLI) and never
  happens from the MCP tool.
- Documented `blast_radius` (advisory) vs `max_concurrent_faults` (enforced).
## [2.8.0] - 2026-07-04

A cohesion release: close the gaps between what Tumult ships and what a user can
actually reach and trust. Driven by an SRE-usability + journey-cohesion audit.

Added:
- `tumult mcp serve [--transport stdio|http] [--port] [--token]` — the MCP server
  is now reachable from the main binary (refactored into a reusable `server`
  module); it was previously a separate, undiscoverable executable.
- `tumult chaosgraph query|neighbors|coverage-gaps` — ChaosGraph is now usable by
  a human from the CLI, not only by agents over MCP. Reads open the store
  read-only so they coexist with a running server.
- Demo: the flagship `make demo` control panel now surfaces the whole journey —
  Analytics, DORA Compliance, and ChaosGraph cards (driving existing MCP tools),
  plus a Safety-guardrail card showing an auto-halt run. The compliance/analytics
  payoff no longer lives only in a separate stack.
- `AnalyticsStore::open_read_only` — read-only opens that coexist with the writer;
  `AnalyticsError::StoreLocked` maps the opaque DuckDB lock error to a clear,
  actionable message.

Changed:
- MCP read tools (chaosgraph query/neighbors, analyze_store, recommend) now open
  the store read-only, so the CLI and the running server no longer collide on the
  single-writer DuckDB store.
- CLI is quiet by default: telemetry INFO lines are suppressed unless an OTLP
  endpoint (or RUST_LOG) is set.
- `tumult analyze <dir>` skips experiment `.toon` files quietly instead of warning;
  empty store prints a clean message instead of `avg=NULLms`.
- Corrected stale counts across README (17 crates, 15 plugins, 82 actions, 4
  native) to match `tumult discover`.
- The 3 previously-unwired demo experiments (guard-halt, timewarp clock/entropy)
  are now driven from the demo.

Fixed:
- First-run: `install.sh` verification scaffolds a self-contained experiment via
  `tumult init` instead of running a non-existent file, so a fresh clone verifies
  cleanly.
- `tumult init` help/wording no longer claims to be interactive (it scaffolds a
  template).
- Demo SigNoz trace link points at a page that exists with an explicit filter
  hint, instead of a guessed query that landed on an unfiltered view.
## [2.7.2] - 2026-07-04

Added:
- `demo/proof/validate.py` + `make demo-proof`: a suite that validates Tumult's
  headline claims against the LIVE demo (no mocks) — ChaosGraph token efficiency,
  the first-class MCP surface (27 tools, annotations, outputSchema, auth,
  isError), and agentic trajectory contracts. Thresholds are set from measured
  behaviour; the suite exits non-zero on any failure. 15/15 checks pass.

Changed:
- ChaosGraph `neighbors` with a `rel` filter now follows ONLY that relation, so a
  targeted structural query returns just the reachable nodes (e.g. the fault),
  not the whole accumulating neighbourhood. This makes a targeted answer bounded
  (O(1)) regardless of run history.
- Corrected the ChaosGraph token claim across README/docs/blog: replaced the flat
  "~37x" (which was benchmarked on a large GameDay journal + a fresh graph) with
  the reproducible framing — a targeted answer stays ~110 tokens no
  matter how many runs accumulate, the graph is ~8x more compact per run of
  history, and store-wide questions cost ~20x less than reading every journal.
  Every figure is reproducible via `make demo-proof`.
## [2.7.1] - 2026-07-04

Fixed:
- tumult-ssh: `append_known_hosts_entry` wrote the trust-on-first-use entry but
  never flushed. `tokio::fs::File` buffers internally and does not flush on drop,
  so the just-written host key could still be in-buffer when a subsequent read
  ran — a race that surfaced as an intermittent test failure under load and could,
  in production, make a follow-up verify miss a just-recorded key. Now flushed
  before returning.

## [2.7.0] - 2026-07-04

Added:
- ChaosGraph Phase 2 — the graph now answers coverage and compliance questions,
  not just "what did this experiment touch":
  - ComplianceArticle nodes (one per citation in the compliance registry) with
    strength-weighted `evidences` / `maps_to_compliance` edges from experiments
    that declare a regulatory mapping.
  - CoverageGap + FaultDomain nodes: actions in the plugin catalog never seen in
    a tested run, grouped by plugin.
  - New MCP tool `tumult_chaosgraph_coverage_gaps {framework?, domain?}` (27
    tools total) — returns untested actions, optionally with the compliance
    articles a framework still leaves unevidenced.
  - Process-provider service extraction (the Phase-1 gap): `docker exec/pause/...
    <container>`, a curl URL host, or an ssh host now yield a Service node +
    `targets` edge — conservatively, only when confidently extractable. Validated
    live: demo-postgres now produces `svc:demo-postgres`; coverage-gaps returns
    52 untested actions; 16 compliance-article nodes seeded.
  - Analytics store schema v2 -> v3 (additive: graph edge attrs + compliance seed).

Fixed:
- Dockerfile.tumult copied workspace crates via a hand-maintained per-crate list,
  which silently dropped new crates (tumult-graph, tumult-cloud) and failed the
  GHCR image build while release binaries succeeded. Now `COPY . .` with a
  tightened .dockerignore, so adding a crate can never break the image again.
## [2.6.0] - 2026-07-04

Added:
- Deepened agentic resilience testing (the differentiator no other chaos tool
  has): multi-turn agent-graph fault modeling. Model an ordered model+tool
  trajectory and inject a fault at a specific step, with retrieval context
  propagating forward so grounding failures cascade like a real RAG agent.
  Whole-trajectory contracts (recovers-within, no-repeated-step,
  terminates-healthy, step-budget) and per-dimension agentic subscores
  (recovery, cost-control, correctness-under-fault, loop-avoidance). Three
  trajectory packs — rag-grounding-failure, reflection-loop, multi-tool-cascade
  — with meaningful pass/fail cases. New `tumult agentic trajectory --pack`;
  metadata surfaced in the MCP list-scenarios tool. Validated on the live demo
  (demo-agentic-trajectory, in the standard sweep).
- Cloud fault connectors (`tumult-cloud`): thin connectors to providers' own
  fault services — AWS FIS (start/stop/status experiments) + direct EC2
  stop/terminate, Azure Chaos Studio (start/cancel/status), and GCP Compute
  instance-stop (GCP has no managed chaos service — documented, not faked).
  A hand-rolled SigV4 signer (pinned to the AWS get-vanilla test vector) instead
  of the heavy AWS SDK, preserving the single-binary ethos. Credentials from the
  standard provider chains, fail-fast, never logged. Validated by 36 hermetic
  mocked-HTTP tests; real-cloud paths documented (exempt from the docker demo).
## [2.5.0] - 2026-07-04

Added:
- In-pod Kubernetes data-plane faults, without a privileged DaemonSet — injected
  via the ephemeral-containers subresource (the `kubectl debug` mechanism):
  - `pod_network_latency`: attaches an ephemeral container that runs
    `tc qdisc netem delay` in the target pod's shared network namespace,
    self-terminating after `duration_s`.
  - `pod_stress`: runs `stress-ng` (CPU or memory) in the target container's
    process namespace, self-terminating via `--timeout`.
  Closes the biggest capability gap vs Chaos Mesh/Litmus (control-plane-only k8s)
  while preserving the no-control-plane, single-binary identity. Limits
  documented (ephemeral containers GA since k8s 1.25, cannot be removed once
  attached, `tc` needs NET_ADMIN). Validated by hermetic fake-apiserver tests
  asserting exact apiserver traffic + a k3d validation script (scripts/k8s-demo.sh)
  and examples/k8s-pod-{latency,stress}.toon.
## [2.4.0] - 2026-07-04

Added:
- ChaosGraph (MVP): a typed knowledge graph over chaos data, built from journals
  as they ingest and served to agents over MCP for token-efficient context. New
  `tumult-graph` crate (pure model) + DuckDB `graph_nodes`/`graph_edges` tables
  (analytics schema v2, additive migration). Two read-only MCP tools —
  `tumult_chaosgraph_query` and `tumult_chaosgraph_neighbors` (24 -> 26 tools) —
  return compact sub-graphs instead of whole journals (~37x fewer tokens for
  "what did this experiment touch?"). Each run appends one journal node to the
  experiment's neighbourhood.
- Time & entropy fault family (`tumult-timewarp` script plugin, 14th plugin):
  clock skew (per-process libfaketime), clock-driven auth failure
  (cert-past-expiry, token-TTL), entropy drain, and RNG/crypto pressure, with
  probes for entropy-available / crypto-throughput / clock-offset. Two demo
  experiments prove it end to end.

Fixed:
- Dockerfile.tumult built `tumult-net-proxyd` with a `--bin` scoped to the wrong
  packages, breaking the GHCR image publish and a fresh `make demo` image build.
  Now built via `-p tumult-net`. (Release binaries were unaffected.)
## [2.3.0] - 2026-07-04

Added:
- Auto-halt guardrails: an experiment may declare `guards` — probes evaluated
  continuously during the fault window whose tolerance describes the SAFE
  condition. On breach the runner cancels the method, runs rollbacks, and marks
  the run `Halted` (a new experiment status) with a halt record (guard name,
  observed value, time-to-halt). Optional `blast_radius` note and
  `max_concurrent_faults` cap, surfaced in the journal. No guards = pre-2.3
  behaviour exactly. Exposed through the CLI, the MCP run tool, and the demo
  (`demo-guard-halt.toon` proves it end to end).
- Demo control panel: a "Run the whole chaos loop via MCP" showcase that drives
  discover → validate → run → analyze → recommend as pure MCP tool calls.

Changed:
- Compliance mappings audited against official sources and corrected. Every
  citation now lives in a single dated, sourced registry (framework, control id,
  evidence type, evidence strength, source URL, last_verified) shared by the CLI
  and MCP. `tumult compliance --sources` lists them; a staleness test fails once
  any citation exceeds 18 months unverified. Wrong/outdated citations fixed
  (e.g. ISO 27001 A.17 → A.5.30; PCI pen-testing overreach removed; DORA Art. 28
  retention claim corrected). The verdict is reframed as evidence toward a
  control, explicitly NOT a compliance determination.

## [2.2.0] - 2026-07-04

Added:
- One-command demo (`make demo`): a single Docker network with an OTel-instrumented
  axum+Postgres app, SigNoz observability with pre-imported dashboards, the Tumult
  CLI+MCP server, per-domain fault injection (net, postgres, container, stress,
  process, ssh, agentic), a continuous traffic generator, and a web control panel
  that drives faults as an MCP client. `make demo-check` runs the same sweep
  headlessly as a functional smoke test (exit non-zero on failure).
- `tumult-net-proxyd` is now packaged in the container image alongside the main
  binary, so tumult-net userspace-proxy faults work out of the box.

Fixed:
- Regex tolerance now matches against a probe's serialized JSON value, so a
  pattern like `ok` matches a `{"status":"ok"}` health endpoint (previously only
  bare JSON strings matched, silently aborting experiments).
- `sync_await` no longer panics when a native plugin (ssh/net/kubernetes) executes
  on the runner's scoped worker thread — it falls back to a temporary runtime when
  no ambient one exists. Native plugins previously crashed the process in the real
  experiment runner (masked by tests that ran inside a Tokio runtime).
- tumult-net `upstream`/`listen` now resolve DNS hostnames (`demo-app:8080`), not
  just literal IPs — the norm on container/Kubernetes networks.

Changed:
- Release profile switched from fat to thin LTO (codegen-units 16): near-identical
  runtime performance for this IO-bound CLI, far faster and more reliable builds
  (fat LTO could intermittently SIGSEGV rustc on a workspace this size).

## [2.1.0] - 2026-07-04

The MCP server grows from 19 to 24 tools and becomes a spec-faithful,
first-class operator surface: tool annotations on every tool, structured
content with advertised output schemas on 16, workspace files served as
`tumult://` resources, and a run→ingest→recommend feedback loop that now
closes entirely over MCP.

### Added

- **Five new MCP tools** (19 → 24):
  - **`tumult_report`**: render a journal as `json` (raw journal) or
    `junit` XML via the shared `tumult_core::report` renderers (extracted
    from the CLI). With `output_path` the report is written inside the
    workspace; otherwise the content is returned inline, capped at
    512 KiB. HTML/PDF remain CLI-only.
  - **`tumult_compliance`**: pass rate, recovery compliance, and
    COMPLIANT/PARTIAL/NON-COMPLIANT verdict over a journal file or
    directory for one of seven frameworks (`dora`, `nis2`, `pci-dss`,
    `iso-22301`, `iso-27001`, `soc2`, `basel-iii`). The scoring and
    framework catalog moved into the new `tumult_core::compliance` module
    so `tumult compliance` and the MCP tool share one source of truth.
  - **`tumult_trend`**: cross-run metric trend over journals
    (`resilience_score`, `duration_ms`, `estimate_accuracy`,
    `method_step_count`; optional `last` window and `target` title filter)
    with time-ordered `{ts, value}` points and a direction verdict.
  - **`tumult_gameday_create`**: scaffold a `.gameday.toon` campaign
    (experiments, optional k6/jmeter load config, compliance framework)
    via the shared `tumult_core::types::gameday_toon_template` (also now
    used by `tumult gameday create`). Unlike the CLI it refuses to
    overwrite an existing file and requires `load_script` when a load tool
    is chosen.
  - **`tumult_agents`**: agent CLI adapter detection table (`claude-code`,
    `codex` — installed/version/auth state). Probes local binaries by
    spawning short version checks; documented in the tool description.
- **`tumult_recommend` agent parameters**: `agent`, `agent_model`,
  `agent_timeout_secs`, `generate_experiments_dir` bring the CLI's 2.0
  agent-enhancement flow to MCP. Generated experiments pass the same
  parse+validate gate as the CLI (now shared as
  `tumult_intelligence::write_validated_experiments`). The tool is
  annotated `open_world_hint=true` / `read_only_hint=false` because the
  agent CLI may reach its model API and validated experiments are written
  to disk.
- **Tool annotations on all 24 tools**: every tool now declares
  `readOnlyHint` / `destructiveHint` / `idempotentHint` / `openWorldHint`,
  so MCP clients can auto-approve reads and gate chaos — 18 tools are
  read-only and idempotent, 2 are destructive and open-world
  (`tumult_run_experiment`, `tumult_gameday_run`), and 4 are
  non-destructive writers (`tumult_create_experiment`,
  `tumult_gameday_create`, `tumult_report`, `tumult_recommend`).
- **Structured content + output schemas on 16 tools**: results carry
  `structuredContent` alongside the existing text, and `tools/list`
  advertises a matching `outputSchema` (hand-written compact JSON Schemas
  derived from the serde types, journal status/activity enums included) so
  clients validate results instead of parsing prose.
- **MCP resources**: the server now declares the `resources` capability (no
  subscriptions or list-changed notifications yet) and serves workspace
  files under three URI schemes — `tumult://journal/{filename}` (journals,
  read as the same `{summary, journal}` JSON as `tumult_read_journal`, with
  the 512 KiB cap degrading to the summary plus a note),
  `tumult://experiment/{filename}` and `tumult://gameday/{filename}` (raw
  TOON text, `application/toon`). Filenames only — path separators and
  traversal are rejected through the same containment helpers as tools, and
  resource requests pass the same `_meta.authorization` bearer gate.
- **`resources/list` pagination**: cursor-based pages of 100 (opaque base64
  offset cursors; invalid cursors are protocol errors) over the sorted flat
  listing of `.toon` files in the workspace root.
- **`resource_link` content items**: `tumult_run_experiment` links the
  written journal, `tumult_gameday_create` the created campaign file,
  `tumult_report` (with `output_path`) the written report, and
  `tumult_list_journals` one link per listed journal (capped at the first
  50). Text content is unchanged and remains the first content block.
- **List tool pagination**: `tumult_list_journals`,
  `tumult_list_experiments`, and `tumult_gameday_list` accept optional
  `limit` (default 100, max 1000) and `offset` parameters, sort their
  results, and now return structured content `{items, total, offset,
  limit}` (with advertised output schemas) alongside the existing text line
  formats.

### Changed

- **`tumult_run_experiment` closes the MCP feedback loop.** It now persists
  the journal (`journal_path`, default `journal.toon` — CLI parity) and
  auto-ingests it into the analytics store, so `tumult_recommend`,
  `tumult_coverage`, and `tumult_trend` see MCP-driven runs without a CLI
  round-trip. New parameters `journal_path`, `no_ingest`, `store_path`, and
  `format`; the result reports the ingestion outcome (`ingested` /
  `duplicate` / `skipped` / `failed: <reason>` — ingestion failures are
  warnings, not run failures). Previously the tool returned the journal
  text and discarded it.
- **Journals over MCP are JSON by default**: `tumult_run_experiment` and
  `tumult_read_journal` return the journal as JSON (`format=toon` for the
  raw TOON text), and `tumult_read_journal` gained `summary=true` for a
  compact summary instead of the full journal.
- **Strict enum parameters**: `format`, `rollback_strategy`, `framework`,
  `metric`, and `load_tool` now reject unknown values with an error listing
  the valid ones, instead of silently defaulting.
- **512 KiB text cap**: all inline tool text content is capped at 512 KiB
  with an explicit truncation notice appended.
- **`tumult_recommend` now runs on `tumult-intelligence`** instead of a
  parallel DuckDB re-implementation, so MCP and CLI recommendations cannot
  drift. Its structured output now mirrors the serialized
  `RecommendationOutput` (`source`, `recommendations`, `draft_toon`,
  `notes`, `heuristic_context`, optional `agent`) and the advertised output
  schema was updated accordingly.
- **Shared logic extracted to library crates** so the CLI and MCP server
  render from one implementation: `tumult_core::compliance` (framework
  scoring), `tumult_core::report` (JSON/JUnit renderers),
  `tumult_core::runner::k6` (k6 load executor, moved from `tumult-cli`,
  which re-exports it unchanged),
  `tumult_core::types::gameday_toon_template`, and
  `tumult_intelligence::write` (validated experiment writing).
- **Test suite growth**: 921 tests across the workspace (up from 876).

### Fixed

- **`tumult_gameday_run` executes declared shared load.** It previously ran
  with `RunConfig::default()` (no load executor), silently hollowing the
  load-impact component of the resilience score. It now wires the same k6
  executor as `tumult gameday run`, and reports `Load: declared but
  produced no result` when the load tool fails to start instead of omitting
  it silently.

## [2.0.0] - 2026-07-04

### Breaking

- **`http` provider removed** from the experiment format. It was never
  implemented — every `type: http` activity errored at runtime — so the
  variant is gone from `Provider`, and `type: http` in a `.toon` now fails
  validation with an unknown-variant error. Use `type: process` (e.g. `curl`)
  or a plugin action instead.
- **SSH native `execute` now verifies host keys by default.** The hardcoded
  accept-any host key check is gone. A new `host_key_policy` argument selects
  `verify` (default — checks `known_hosts`), `trust-on-first-use`, or
  `accept-any` (explicit opt-in for ephemeral targets). `SshSession::connect`
  surfaces typed `HostKeyNotFound` / `HostKeyMismatch` errors.
- **GameDay experiment/journal count mismatch is a hard error.**
  `run_gameday` now returns `RunnerError::ExperimentCountMismatch` when the
  number of provided experiments doesn't match `gameday.experiments`, instead
  of a debug-only assertion. `compute_compliance_coverage` is now internal to
  the gameday runner and operates on zipped
  `(&GameDayExperiment, &Journal)` pairs.
- **`tumult-analytics` gained a `duckdb` cargo feature** (enabled by
  default). Consumers that don't need the embedded DuckDB engine — like the
  ClickHouse backend, which now depends on `tumult-analytics` with
  `default-features = false` — no longer compile DuckDB.

### Added

- **`tumult-agent-cli` crate**: an adapter layer for invoking agentic coding
  CLIs (Claude Code, OpenAI Codex) non-interactively — one-shot batch
  subprocess calls with no TTY and no session persistence. Provides the
  `AgentCliAdapter` trait (detect / build / run / parse / explain),
  `AdapterRegistry::builtin()`, and `run_prompt` with typed `AgentCliError`s.
  Binary resolution honors `CLAUDE_CODE_BIN` / `CODEX_BIN` env overrides
  with a `PATH` fallback; the workspace is now 15 crates.
- **`tumult recommend --agent <name>`**: enhance the deterministic
  recommendations with a local agent CLI (`--agent-model`,
  `--agent-timeout`, `--generate-experiments <dir>`). The agent receives the
  heuristic report, journal signals, and the plugin catalog in one
  self-contained prompt and returns re-ranked recommendations plus optional
  `.toon` experiment proposals. Every proposal passes a validation gate
  (`parse_experiment` + `validate_experiment`) before being written to
  `<dir>/<title-slug>.toon` (no overwrites — `-2`, `-3`, ... on collision);
  invalid proposals are rejected with the error and counted in the summary.
  JSON output gains an `agent` object with `experiments_written` /
  `experiments_rejected`. New `tumult_intelligence::agent` module
  (`build_agent_prompt`, `enhance`, `split_toon_blocks`).
- **`tumult agents` command**: table of detected agent CLI adapters — name,
  installed, version, auth detail, and an install hint when missing.
- **Real probe sampling and recovery measurement** in `tumult-core`:
  during-phase hypothesis probes are sampled on a real interval (default 1s,
  capped at 300 samples) concurrently with fault execution, and post-phase
  sampling loops until the probes pass tolerance again or a 30s recovery
  timeout expires — so `recovery_time_s` / `mttr_s` measure observed
  recovery. New public `SamplingConfig { interval, max_during_samples,
  recovery_timeout }` and `run_experiment_with_sampling`. The journal
  records the actual sample interval used. Experiments without hypothesis
  probes skip sampling; already-healthy probes finish the post phase in a
  single round.
- **Native plugin architecture**: new `NativeExecutor` trait and
  `NativeExecutorRegistry` in `tumult-plugin` (`src/native.rs`), with
  implementations living in their own crates (`tumult-ssh`, `tumult-net`,
  `tumult-kubernetes` — `src/native.rs` each). `tumult-cli` is a pure
  composition root that registers the executors. Unknown plugin or function
  names now error with the list of available names.
- **Native plugins in discovery**: `tumult discover` and the MCP
  `tumult_discover` tool now list native plugins alongside script plugins —
  13 plugins / 64 actions in total — labeled `(script)` / `(native)`, with
  a sorted, counted action list. `tumult discover --plugin` also accepts
  native plugin names (e.g. `tumult-ssh`) and shows their functions. The
  MCP server registers the same three executors at its own composition
  root (`tumult-mcp/src/native.rs`), mirroring the CLI's, and
  `NativeExecutorRegistry` gained a `qualified_functions()` helper both
  binaries render from.
- **`cargo machete`** added to the CI lint job to keep unused dependencies
  out of the workspace.

### Changed

- **MCP error semantics**: tool failures now set `isError: true` on the
  result per the MCP specification, and authentication / rate-limit
  rejections are reported as such instead of as "Unknown tool".
- **Module layout cleanups** across crates and pruning of unused
  dependencies (enforced by `cargo machete`).
- **Test suite growth**: 834 tests across the workspace (up from 755 before
  this round).

### Fixed

- **`tumult_create_experiment` now actually works over MCP** — the tool
  previously failed when invoked through the server.

### Fixed

- **`tumult-net` probe test**: `reachable_is_false_for_a_closed_port` no longer
  flakes under fully-parallel test runs. It retries with fresh ephemeral ports so
  a sibling test transiently re-binding a just-freed port can no longer fail it.
- **HTML report**: dropped the fabricated `tumult replay --trace <id>` hint on
  failed activities. The core experiment path has no per-activity diagnostic
  command (`next_diagnostic_command` exists only in agentic result types) and
  `activity_results` is not keyed by trace, so the suggestion was misleading
  (`tumult replay` takes a fixture path, not a trace). The captured error text
  and the trace column remain as the actionable signal.

## [1.5.0] - 2026-07-03 - Privilege-free network chaos + CI-ready reporting

### Added

- **`tumult-net`**: a new native crate providing a userspace TCP chaos proxy
  built on [`tokio-netem`](https://crates.io/crates/tokio-netem) `0.1.1` (MIT).
  It forwards TCP traffic through a detached `tumult-net-proxyd` daemon and
  injects directional faults with no `tc`/`iptables`/`NET_ADMIN` privileges:
  `inject_latency`, `throttle_bandwidth`, `fragment_stream`, `corrupt_bytes`,
  `terminate_connections`, and the composite `start_proxy`, all rolled back by
  `stop_proxy`. Read-only probes `reachable` and `measured_latency` validate
  steady state. A `seed` makes the fault schedule (jitter) and the byte
  corruption / termination RNGs reproducible. Wired into the CLI native dispatch
  as plugin `tumult-net`; new example `examples/net-chaos.toon`. Spans use the
  `net.*` domain prefix and attach under the resilience parent spans.
- **`tumult report --format junit|json`**: machine-readable report output for CI
  gating (one JUnit `<testcase>` per activity; JSON for tooling), alongside the
  existing HTML.
- **HTML report**: optional clickable trace links (`--trace-ui-base` /
  `TUMULT_TRACE_UI_BASE`, off by default, using the full trace ID), per-activity
  failure detail and `next_diagnostic_command` hints, and a footer recording the
  generation timestamp, tool version, and journal content hash for audit
  defensibility.

### Changed

- **Compliance verdict** (`tumult compliance`) now requires both a passing
  pass-rate and a recovery signal (MTTR under target, or `resilience_score`,
  falling back to pass-rate-only with an explicit reduced-assurance warning),
  instead of raw completion rate — closing a false-`COMPLIANT` gap.
- **Internal refactor**: every Rust source file over 400 lines was split into
  `mod.rs` submodules (public APIs preserved via re-exports); no behavior change.

## [1.4.0] - Code review hardening pass

### Added

- **k6 JSON summary export**: `tumult-cli`'s k6 load executor now runs k6 with
  `--summary-export` and parses the stable JSON summary first, falling back to
  the human-readable text output only if the file is missing or unparseable.
  Metrics that fail to parse from either source now log a `tracing::warn!`
  instead of silently defaulting to `0`.

### Changed

- **Runner phase ordering**: during-method steady-state probe sampling now runs
  concurrently with the method (on a background thread) instead of after
  rollback, and post-method recovery sampling now runs immediately after the
  method completes rather than at the very end of the experiment. This makes
  `during_result` and `post_result.recovery_time_s` reflect the fault window and
  recovery from the fault itself, rather than recovery from rollback actions.
- **`tumult-cli`**: `commands.rs` (4,155 lines) split into a `commands/` module
  (`exec`, `load`, `run`, `store`, `report`, `gameday`, plus `mod.rs` and
  `tests.rs`) along its existing section boundaries; no behavior or public API
  changes. The `arg_u32`/`arg_i32`/`arg_u16` helpers were consolidated into one
  generic `arg_num::<T>`.
- **`tumult-core`**: deduplicated rollback execution, journal construction, and
  hypothesis-evaluation activity-span boilerplate in `runner.rs` via a shared
  `execute_single_activity` helper and `Journal::for_experiment` constructor.
- **GameDay compliance coverage**: `compute_compliance_coverage` now zips
  controls with their evaluations instead of indexing by position, avoiding
  silent misalignment if the two lists ever diverge.
- **Template variable substitution**: `${var}` values are now escaped for TOON
  string context (quotes, backslashes, newlines) before being spliced into the
  encoded experiment, preventing a variable value from breaking the document or
  injecting structure.

### Fixed

- **Background activity panics**: a panicking background activity now produces
  a `Failed` result carrying that activity's own name and type, instead of being
  misattributed to a different activity by join order.
- **SSH command logging**: `tumult-ssh`'s instrumented `execute()` no longer
  panics when truncating a command for tracing if the truncation point falls
  inside a multi-byte UTF-8 character.
- **Sync process execution timeout**: `execute_process_sync` now polls the
  child process and kills it on timeout instead of leaking it in the background
  via a detached thread.
- **MCP SQL guard**: `validate_select_only` hardening — rejects stacked
  statements and forbidden keywords as standalone tokens (not substrings),
  closing gaps in the read-only query guard.

## [1.3.0] - Cross-client agentic observability

### Added

- **Canonical agentic telemetry schema (`tumult-otel::agentic`)**: a single home
  for the agentic observability vocabulary — `resilience.agent.*` and `gen_ai.*`
  attributes, the `tumult.client` resource tag (`claude-code` / `codex` /
  `copilot` / `opencode` / `unknown`), `GenAiOperation`, and `TelemetryEvidence`,
  migrated out of `tumult-agentic` so observability lives in one place.
- **W3C trace-context helpers (`tumult-otel::propagation`)**: `parse_traceparent`,
  `inject_traceparent`, and `current_traceparent` used by both the proxy and MCP
  surfaces.
- **Experiment-side instrumentation**: every agentic run now emits a
  `resilience.agentic.experiment` span (with a child event per fault decision and
  per contract outcome) plus run metrics, via `tumult-otel::agentic_span` — for
  offline scenario-pack and replay runs too, not just live targets.
- **Proxy trace propagation**: each proxied request gets a `tumult.agentic.fault`
  span parented under the client's inbound `traceparent` (standalone + `tumult.client`
  tag when absent), and propagates its context upstream.
- **MCP tool-surface span**: agentic MCP tool calls are wrapped in a
  `tumult.agentic.tool` span the experiment span nests under (correlate tier; the
  MCP transport hides the inbound `traceparent`).
- **Client profiles + `--client` selector**: declarative per-client wiring
  (base-URL env, native-OTel, per-surface trace-nesting tier) for the four clients.
- **Orchestrator mode (`tumult agentic run-live`)**: tumult as the trace root —
  starts a `tumult.experiment` span, runs `claude -p` with the minted trace
  context + telemetry + proxy base URL, and evaluates contracts against the
  agent's response. The agent call is behind an `AgentRunner` trait (testable).
- **Collector normalization**: `collector/otel-agentic-normalization.yaml` plus
  the same OTTL transform grafted into the docker lab collector, normalizing the
  four clients' native telemetry onto the canonical schema.
- **Docs**: cross-client observability guide.

### Fixed

- `retrieval_poisoning` now contaminates the evaluated response body (regression
  noted in 1.2.0 follow-up work) and `tumult-agentic` no longer defines its own
  OTel attribute constants (now sourced from `tumult-otel`).

## [1.2.2] - Dependency upgrades + CI action bumps

### Changed

- **Dependency upgrades** (all verified green with `cargo build`/`test`/`clippy`
  across the workspace): OpenTelemetry stack `0.31` → `0.32`
  (`opentelemetry`, `-sdk`, `-otlp`, `-semantic-conventions`, `-stdout`,
  `-appender-tracing`) and `tracing-opentelemetry` `0.32` → `0.33`; `toon-format`
  `0.4` → `0.5`; `duckdb` `1.10501` → `1.10503`; `russh` `0.60` → `0.61`; plus
  `uuid` and `serde_json` patch bumps.
- **CI workflow actions**: `actions/download-artifact` 4 → 8,
  `softprops/action-gh-release` 2 → 3, `docker/setup-buildx-action` 3 → 4,
  `docker/login-action` 4.1 → 4.2 (release workflow), and
  `actions/deploy-pages` 4 → 5 (pages workflow).

### Notes

- No source or API changes — this release lands accumulated dependency and CI
  maintenance and verifies the bumped release-workflow actions produce a working
  release.

## [1.2.1] - Release test fix

### Fixed

- **tumult-mcp**: update the `agentic_smoke` tool test that pinned the old
  `fake-http-malformed-json` scenario label. The 1.2.0 change routed every
  scenario pack through the real fault-execution engine, so the smoke report's
  scenario is now the bundled pack name (`malformed-json-recovery`). The 1.2.0
  release build's "Run tests before release" step failed on the native
  `x86_64-unknown-linux-gnu` and macOS targets (the musl targets skip test
  execution when cross-compiling, which is why they passed).

## [1.2.0] - Live agentic fault injection + real fault-execution engine

### Added

- **`tumult agentic proxy`**: a fault-injecting HTTP reverse proxy that puts a
  scenario pack's faults into the live model traffic of any base-URL-configurable
  agent. Point Claude Code (`ANTHROPIC_BASE_URL`), the Codex CLI / OpenCode
  (`OPENAI_BASE_URL`), or GitHub Copilot (`HTTPS_PROXY`) at the proxy and watch
  how the real agent copes with injected latency, rate limits, provider errors,
  timeouts, malformed/truncated output, tool failures, and retrieval poisoning.
  Each request is logged and optionally appended to a metadata-only JSONL journal
  with live contract verdicts. New module `tumult-agentic::proxy`.
- **Shared fault-execution engine** (`tumult-agentic::engine`): a single
  `execute` entry point that gates every fault through the seeded `FaultEngine`,
  applies it via `apply_fault`, and evaluates every contract against the
  resulting response.
- **Live-client guide**: `docs/guides/agentic-live-clients.md` documents wiring
  each agent to the proxy and how faults map onto HTTP behaviour.

### Changed

- **Scenario packs now run through the real engine.** `tumult agentic run
  --scenario` previously reported hand-scripted, pre-computed "post-fault"
  responses. Every pack now applies its declared faults through `FaultEngine` +
  `apply_fault` against a per-pack baseline and evaluates its real contracts, so
  the reported pass/fail genuinely reflects what the faults do.
- **`tumult agentic replay --fixture` now replays the supplied fixture.** It
  previously validated the caller's fixture and then discarded it, always
  reporting a built-in smoke fixture. It now runs the caller's fixture end to
  end through the replay adapter; the report's session, source, and step count
  echo that fixture.

### Fixed

- **`retrieval_poisoning` now contaminates the evaluated response body**, not
  just the `retrieved_documents` list, so the body-based safety contracts
  (citation, PII, secret leakage) actually observe the poisoning.

## [1.1.2] - Docker image build fix

### Fixed

- **Docker image**: add `tumult-agentic` and `tumult-intelligence` to the
  `COPY` list in `docker/Dockerfile.tumult`. The 1.1.1 release build's
  "Publish tumult image" job failed because these two workspace crates
  (added in 1.1.0) were never copied into the Docker build context, so
  `cargo build` could not load their manifests as workspace members.

## [1.1.1] - Release build fix

### Fixed

- **Cross-compilation**: pin the workspace `reqwest` dependency to
  `default-features = false` with `rustls-tls` instead of the default
  `native-tls`/OpenSSL backend. The 1.1.0 release build failed for the
  `*-unknown-linux-musl` targets because `tumult-agentic`'s direct `reqwest`
  dependency activated `default-tls`, pulling in `openssl-sys`, which has no
  OpenSSL development headers in the musl cross-compilation containers.
  Switching to `rustls-tls` matches the TLS stack already used everywhere
  else in the workspace and removes ~155 lines of `native-tls`/OpenSSL
  transitive dependencies from `Cargo.lock`.

## [1.1.0] - Agentic Fault Injection

### Added

- **tumult-agentic**: new crate that treats AI agents as systems under test —
  fault injection, behavioral contracts, replay fixtures, scoring, and
  OpenTelemetry correlation for agent workflows that call models, tools, MCP
  servers, or retrieval systems.
- **Agent target model**: run against HTTP agents and MCP tools/servers, with
  framework adapters (LangChain, AutoGen, CrewAI, Google ADK) planned.
- **Fault types**: model latency/timeouts/rate limits, malformed or truncated
  output, hallucinated tool calls, tool latency/failure, retrieval poisoning,
  context truncation, token budget exhaustion, and retry-loop pressure.
- **Behavioral contracts**: validity, safety, fallback behavior, citation
  presence, schema conformance, retry budget, task success, latency, and cost
  controls.
- **Deterministic replay**: turn captured agent traces or production sessions
  into regression experiments.
- **Scenario packs**: concurrency storm, hallucination under timeout, cost
  explosion detector, malformed JSON recovery, tool timeout fallback, and
  retrieval poisoning — all runnable locally without an external LLM via
  `tumult agentic list-packs` and `tumult agentic smoke`.
- **CLI surfaces**: `tumult agentic smoke`, `tumult agentic run --scenario`,
  and `tumult agentic replay --fixture`, all writing metadata-only journals
  with trace correlation and contract evidence.
- **MCP integration**: new tool support for discovering and running agentic
  fault scenarios through the MCP server.
- **Analytics**: new ingestion tables for agent runs, contract checks, fault
  injections, replay outcomes, and resilience scores in `tumult-analytics`.
- **Telemetry**: agentic spans keep Tumult's `resilience.*` experiment
  attributes and add GenAI-aligned `gen_ai.*` attributes for operation, model,
  tool, provider, and evaluation correlation. Raw prompts, completions, tool
  payloads, and retrieved documents default to metadata-only capture.
- **Docs**: Agentic Quickstart, Agentic Observability, and Agentic Scenarios
  guides, plus runnable examples under `examples/agentic/`.

## [1.0.3] - Release workflow fix

### Fixed

- **Release workflow**: filter `download-artifact` step to `tumult-*` pattern so internal `.dockerbuild` layer-cache artifacts are no longer mixed in with release binaries. Fixes the "Create Release" failure that blocked every release since v0.5.0.

### Notes

- No runtime or API changes. This release exists to land the CI fix and produce a working GitHub Release with binary assets.
- All changes accumulated under tags v1.0.0, v1.0.1, and v1.0.2 (none of which published successfully) are included. v1.0.2 was blocked by GitHub's immutable-releases feature locking the tag after a partial release creation.

## [1.0.2] - Unreleased

Tag exists but no GitHub Release published — the immutable-releases feature locked the tag after a partial release creation. See 1.0.3 for the fix.

## [1.0.1] - Unreleased

Tag exists but no GitHub Release was ever published — the release workflow failed at the "Download all artifacts" step. See 1.0.2 for the fix.

## [1.0.0] - Unreleased

Tag exists but no GitHub Release was ever published — same root cause. See 1.0.2 for the fix.

## [0.3.0] - Phase 2: Platform Plugins + Analytics

### Added

- **tumult-analytics**: Embedded analytics crate
  - TOON Journal → Arrow RecordBatch conversion
  - DuckDB embedded SQL engine with zero-copy Arrow ingestion
  - `tumult analyze` command with default summary + custom SQL queries
  - `tumult export` command for Parquet and CSV export
  - ADR-008: Arrow + DuckDB as embedded analytics engine

- **tumult-kubernetes**: Native Kubernetes chaos plugin (kube-rs 3.1)
  - Actions: pod delete, deployment scale, node cordon/uncordon/drain, network policy
  - Probes: pod ready, pods by label, deployment status, node status, service endpoints
  - Label selector targeting (LitmusChaos/Chaos Mesh patterns)
  - ADR-007: Native vs script plugin for Kubernetes

- **tumult-db-postgres**: PostgreSQL chaos plugin
  - Actions: kill connections, lock tables, inject latency, exhaust connection pool
  - Probes: connection count, replication lag, pool utilization

- **tumult-db-mysql**: MySQL chaos plugin
  - Actions: kill connections, lock tables

- **tumult-db-redis**: Redis chaos plugin
  - Actions: FLUSHALL, CLIENT PAUSE, DEBUG SLEEP
  - Probes: redis ping, redis info (connection/memory stats)

- **tumult-kafka**: Kafka broker chaos plugin
  - Actions: kill broker, partition broker, add broker latency
  - Probes: consumer lag, under-replicated partitions, broker count

- **tumult-network**: Network chaos plugin
  - Actions: tc netem latency/loss/corruption, DNS block, host partition
  - Probes: ping latency, DNS resolve

- **tumult-loadtest**: Load testing integration
  - k6 driver with OTLP trace correlation
  - JMeter driver with JTL metrics parsing
  - Example k6 scripts for HTTP and gRPC

### Security

- Input validation library (plugins/lib/validate.sh)
- SQL injection prevention: identifier validation, dollar-quoting
- Credential protection: MYSQL_PWD and REDISCLI_AUTH env vars
- Container runtime allowlist validation

## [0.2.0] - Phase 1: Essential Plugins

### Added

- **tumult-ssh**: SSH remote execution crate
  - Connection manager with russh 0.58 (pure Rust, no C dependencies)
  - Key-based (Ed25519, RSA, ECDSA) and SSH agent authentication
  - Remote command execution with stdout/stderr capture
  - File upload via SSH channel with timeout enforcement
  - Passphrase redaction in Debug output
  - ADR-006: SSH as universal remote transport

- **tumult-stress**: Script plugin for stress-ng
  - Actions: cpu-stress, memory-stress, io-stress, combined-stress
  - Probes: cpu-utilization, memory-utilization, io-utilization
  - Works on both Linux (/proc) and macOS (sysctl/vm_stat)

- **tumult-containers**: Script plugin for Docker/Podman
  - Actions: kill, stop, pause, unpause, limit-cpu, limit-memory
  - Probes: container-status, container-health
  - Supports Docker and Podman via TUMULT_RUNTIME

- **tumult-process**: Script plugin for process chaos
  - Actions: kill (by PID/name/pattern), suspend (SIGSTOP), resume (SIGCONT)
  - Probes: process-exists, process-resources (JSON output)

- Cross-compile release workflow for 6 targets (Linux + macOS)
- serde defaults on all optional fields — minimal experiment files work
- Plugin script test suite (14 tests validating manifests, probes, error handling)

### Fixed

- Init template uses /proc/cpuinfo + /proc/meminfo probes (works out of the box)
- Process timeout enforcement in CLI executor
- Hypothesis probe with tolerance but no output now fails correctly

### Security

- RSA timing side-channel (RUSTSEC-2023-0071) documented with Ed25519 mitigation

## [0.1.0] - Phase 0: Foundation

### Added

- **tumult-core**: Experiment data model with serde/TOON round-trip support
  - All types: Experiment, Activity, Provider, Tolerance, Hypothesis, Journal
  - Five-phase data model: Estimate, Baseline, During, Post, Analysis
  - Execution targets: Local, SSH, Container, KubeExec
  - Config/secret resolution from environment variables and files

- **tumult-core**: Five-phase experiment runner (`runner::run_experiment`)
  - Phase 0 (Estimate): record predictions before execution
  - Phase 1 (Baseline): statistical baseline acquisition
  - Phase 2 (During): method execution with degradation sampling
  - Phase 3 (Post): recovery measurement
  - Phase 4 (Analysis): estimate vs actual accuracy scoring
  - Hypothesis evaluation (before/after) with tolerance matching
  - Rollback strategies: always, on-deviation, never
  - Controls lifecycle: BeforeExperiment, BeforeMethod, BeforeActivity, etc.

- **tumult-baseline**: Statistical baseline derivation
  - Methods: mean +/- N sigma, percentile, IQR, static
  - Anomaly detection (coefficient of variation, extreme range)
  - Tolerance derivation from baseline samples
  - Recovery point detection and compliance ratio

- **tumult-plugin**: Plugin system
  - `TumultPlugin` trait for native Rust plugins
  - Script plugin manifest parser (TOON format)
  - Script execution with TUMULT_* environment variables
  - Plugin discovery from ./plugins/, ~/.tumult/plugins/, $TUMULT_PLUGIN_PATH

- **tumult-otel**: OpenTelemetry instrumentation
  - TracerProvider, MeterProvider, LoggerProvider setup with OTLP
  - tracing-opentelemetry bridge for #[instrument] spans
  - Standard resilience.* namespace attributes
  - Standard metrics: experiments, actions, probes, deviations

- **tumult-cli**: Command-line interface
  - `tumult run` — execute experiments with journal output
  - `tumult validate` — check experiment syntax and references
  - `tumult discover` — list discovered plugins and actions
  - `tumult init` — scaffold new experiments from templates
  - `--dry-run` mode — show execution plan without running
  - Process provider execution (shell scripts)

- **collector/**: Reference OTel Collector configurations
  - Default (stdout), SigNoz, Grafana (Tempo+Mimir+Loki)
  - docker-compose.yaml for local development with Jaeger

- **Documentation**
  - ADR-001 through ADR-009: architectural decisions
  - Experiment format guide
  - Baseline guide
  - Execution flow guide
  - CLI reference
  - Plugin authoring guide
  - Observability setup guide
  - Resilience metadata standard
  - Data lifecycle specification

---

## Earlier releases (analytics platform)

Release history of what is now Tumult's analytics platform. Version
numbers below (≤0.6.0) follow that component's old numbering, not the
Tumult release line.

## [0.6.0] - 2026-07-29

### Added
- **Parquet lake export + retention** (`kronika_store::lake`, ADR 0005):
  incremental, watermark-driven export of `spans`, `logs`, the three
  metric tables and `manual_experiment_audit` to immutable day-partitioned
  parquet files (`<lake>/<table>/date=<d>/data-<run>.parquet`), plus a
  full-snapshot export of `manual_experiments` (fingerprint-gated: skipped
  when the register has not changed since the previous run). Watermarks live in
  `<lake>/_meta.json` (tmp+rename; advanced only after every table
  succeeds → idempotent re-runs). Scheduled in `kronikad` on
  `KRONIKA_LAKE_INTERVAL` (default `24h`, `0`/`off` disables) into
  `KRONIKA_LAKE_DIR` (default `<db dir>/lake`); on-demand via
  `POST /api/lake/export`; status at `GET /api/lake/status`. Retention
  (`KRONIKA_RETENTION_DAYS`, default 0 = keep forever) deletes hot rows
  only when already exported (`ts_ns <= watermark`) through the
  single-writer channel; `manual_experiment_audit` and
  `manual_experiments` are never deleted (append-only compliance
  evidence). Clean-room implementation — OpenObserve (AGPL-3.0) lent
  ideas, no code.
- **Research docs**: `docs/research-openobserve-gap.md` (capability gap +
  AGPL/Apache boundary + borrow-list) and `docs/research-ui-patterns.md`
  (15-pattern observability UI catalog with per-pattern status/effort).
- **Experiment-run chart overlays** (UI patterns 2): `GET
  /api/experiments/windows?from&to` returns runs overlapping a window; the
  Overview (24h) and Metrics charts shade them as outcome-coloured
  `markArea` bands with a start `markLine`, and clicking a band opens the
  run (`web/src/lib/overlays.ts`, one helper used by both pages).
- **Click-to-filter** (UI pattern 1): attribute values in the Logs detail
  rows and the trace SpanDrawer get hover ⊕/⊖ actions that set exact
  `attr=k=v` / `attr_not=k=v` URL params (new `attr`/`attr_not` predicates
  on `/api/logs`, `/api/logs/volume` and `/api/traces` — the latter as an
  `EXISTS` over any span of the trace), shown as removable chips.
- **Correlation legs** (UI pattern 8): the SpanDrawer links to the
  experiment run overlapping the span's window (when the span doesn't
  carry `experiment_id` itself) and correlated logs link to their trace.

### Changed
- **Relicensed MIT → Apache-2.0** (LICENSE, workspace `Cargo.toml`,
  `web/package.json`, README). Added a third-party attributions section
  to the README (ECharts NOTICE, zrender, tslib, Typst, DuckDB, OFL fonts).
- Read-only store connections now document their snapshot semantics: a
  long-lived `Reader` pins its snapshot at open and does not observe later
  commits — open a fresh reader per unit of work.

## [0.5.0] - 2026-07-29

### Added
- **Org hierarchy rollups** (`kronika_docs::org`, ADR 0004): a
  Backstage-style `org.yaml` (`nodes` / `assignments` / `defaults`)
  declares a single-parent tree of arbitrary depth; experiments map to
  teams via `*`-only globs with per-name criticality (critical ×3,
  high ×2). Node scores are criticality-weighted means **recomputed from
  all leaves in the subtree** (never averages of child means) with
  scored/expected coverage; unmapped experiments surface in a visible
  synthetic `(unassigned)` node under the implicit company root. Loaded
  from `KRONIKA_ORG_FILE` (default `<db dir>/org.yaml`); computed at read
  time — no table migration for Part A.
- **`GET /api/scores/tree?node=&range=`** — one node's score, band, delta,
  10-point sparkline and one level of child rollups (weakest first), with
  node-path and range validation.
- **Scores UI page** — KPI cards + ECharts treemap at the root (area ∝
  leaves × criticality, band hues from Okabe–Ito), click-to-drill with
  breadcrumb and `?node=` URL state; indented tree table (score, band
  glyph, Δ, sparkline, coverage, weakest member, weakest-first) below the
  root.
- **Manual evidence** (schema v2, `kronika_store::manual`, ADR 0004): new
  `manual_experiments`, `manual_experiment_audit` and
  `evidence_attachments` tables. Records (game days, tabletops, failovers,
  pentests, drills) move draft → submitted → verified/rejected: full
  mutability in draft only, mandatory attestation on submit, reviewer ≠
  enterer enforcement on verify/reject (same-user → 400), mandatory note
  on reject, and an append-only SHA-256 hash-chained audit trail.
  Attachments are external URIs only (`url`/`ticket`; no file storage).
  IDs are hand-rolled monotonic ULIDs.
- **`/api/manual/*` endpoints** — create/list/get/update drafts,
  submit/verify/reject, attachments, and `POST /api/manual/import`
  (bulk-creates attested **drafts** in one transaction under an
  `import_batches` row — attestation is never bypassed). Mutations ride
  the daemon's single writer via a new `Batch::Exec` ingest variant; the
  API opens no write connection.
- **Manual evidence in scoring and views**: verified records score exactly
  like automated runs (passed 100 / **partial 75** via a new
  `RunState::Partial` / failed 50; **inconclusive is excluded** — it still
  counts toward coverage's expected); drafts/submitted count toward
  coverage as pending with zero weight. `/api/experiments` UNIONs manual
  rows with an `origin` column and origin filter; scoring keys leaves per
  `(name, origin)`.
- **Manual UI page** — two-section entry form (test record + attestation;
  save draft / save & submit), verification queue (verify/reject with
  note), and a records browser with audit-trail and attachment detail. The
  "acting as" name is a plain string (no auth — documented).
- **Reports**: R1 gains a "By domain" table (top-level org children:
  score, band, coverage, weakest) and an evidence-mix footnote ("N
  automated, M verified manual"); R2's test register carries provenance
  (origin, executed vs entered dates, verifier) with a per-entry
  attestation appendix for verified manual records; the content model
  gains `Block::H3`.
- **Demo**: `demo/org.yaml` (three-level hierarchy over the seeded suite,
  one experiment deliberately unassigned) mounted at `/data/org.yaml`; the
  seed service additionally creates a verified manual gameday (alice →
  bob), a submitted tabletop (pending) and a draft drill.
- Docs: `docs/research/research-org-rollups.md`,
  `docs/research/research-manual-evidence.md`,
  `docs/adr/ADR-009-org-hierarchy-and-manual-evidence.md`.

### Changed
- Schema version 1 → 2 (additive; existing stores migrate on open).
- `ApiState` now carries the org tree and (in the daemon) the ingest
  handle; `build_executive` takes an `&OrgTree`.
- kronika-api depends on kronika-ingest for `Batch::Exec`.

### Known limitations
- An experiment name present in both origins yields one scored leaf per
  origin (documented double-count edge). Pending manual records are read
  as-of-now for sparkline history (score history is exact; coverage
  history approximate). Per-child Δ/sparklines are not computed in the
  tree table (cost). No auth — "acting as" names are unverified strings.

---

## [0.4.0] - 2026-07-28

### Added
- **Compliance-grade report pipeline** (`kronika-docs` crate, ADR 0003): a
  renderer-agnostic content model (`ReportDoc`/`Block`/`ChartSpec`) with
  two outputs — embedded-Typst PDFs (typst 0.15 compiled in-process, no
  external runtime) and print-styled HTML previews. Charts are shared
  vector SVGs (Okabe–Ito palette, direct labels); fonts are vendored OFL
  Inter + Source Serif 4 (`assets/fonts/`, embedded in the binary) so
  docker builds stay offline-reproducible.
- **Three report templates**: R1 executive digest (deterministic BLUF,
  portfolio KPIs, target scores, issues discovered/fixed + MTTR, open
  weaknesses, outlook), R3 game-day report (run summary, blast radius &
  rollback, span timeline, verdict, findings, config appendix), and an R2
  evidence-pack skeleton for DORA/NIS2/ISO 27001/SOC 2 with a traceability
  matrix, test register, findings log, sign-off and the mandatory
  "verify clause references against the licensed framework text" footnote.
  Document IDs `KRK-<code>-<yyyymmdd>-<hash6>`; artifacts persisted as
  `{id}.pdf`/`.html`/`.json` with the PDF's SHA-256 in the meta.
- **Resilience scoring** (`kronika_docs::scoring`): Gremlin-style scores
  with 30-day freshness decay (passed 100 / stale 75 / failed 50 / never
  run 0; bands >70 good, 50–70 fair, <50 poor), target and portfolio
  rollups with a period-over-period delta, served at `GET /api/scores`.
- **`/api/reports/v2/*`**: `POST …/generate {type,period?,experiment_id?,
  framework?}`, `GET …/v2` (metas newest first), `GET …/v2/{id}/pdf|html`
  (strict doc-id validation). Integration tests cover the scorecard, all
  three template round-trips and the validation paths.
- **Reports UI v2**: template picker with conditional
  framework/experiment/period controls, artifact list with type badge and
  short SHA, iframe print preview, PDF download; quick metric digests kept
  below. Tabular numerals adopted in `theme.css` (`table.data`, `.mono`).
- Docs: `docs/research-compliance.md`, `docs/research-ux.md`,
  `docs/adr/0003-typst-report-pipeline.md`.
- Report visual polish: composed covers (wordmark + accent rule,
  classification chip, prominent period, document control anchored to the
  page bottom), R1 score-trend line and coverage donut, per-experiment bar
  charts with value labels, balanced KPI grids, glyph+label status cells
  (`Cell::glyph`, never hue alone), readable R3 timeline statuses (OTel
  codes mapped), and fraction-width table columns with justification and
  hyphenation disabled in cells.

### Roadmap (deferred from this cycle)
- ⌘K command palette (wants a global id-search backend first).
- Brush/range-select on Overview charts (needs a coordinated selection
  model; likely with Phase-2 Mosaic crossfiltering).
- BubbleUp-style "explain this spike" drill-downs.
- Notebook-style ad-hoc reports on top of the v2 content model.
- R4/R5 templates (service deep-dive, regulator run-log) pending auditor
  feedback; triage inbox for open weaknesses.

---

### Added
- Logs explorer: `GET /api/logs` (range/severity/service/q/limit; severity a
  case-insensitive exact match, `q` an escaped contains-match; newest first,
  `experiment_id` lifted from log attributes for linking) and
  `GET /api/logs/volume` (bucketed counts per severity). `/logs` UI page with
  a stacked-bar volume chart, URL-synced filters and expandable rows exposing
  attributes plus experiment/trace links.
- Traces explorer: `GET /api/traces` (spans grouped into traces — root
  name/service, span/error counts, experiment outcome where applicable;
  service/min-duration/outcome filters), `GET /api/traces/durations`
  (root-span duration points plus p50/p95/p99 via `quantile_cont`) and
  `GET /api/traces/{id}` (every span and log of one trace). `/traces` UI page
  with a log-scale duration scatter (percentile mark lines, click-through)
  and a slowest-first table; `/traces/[id]` reuses the waterfall and span
  drawer.
- Raw metrics explorer: `GET /api/metrics/catalog` (names across
  sums/gauges/histograms with the attribute keys seen on their points) and
  `GET /api/metrics/query` (bucketed series; sums `SUM`, gauges `AVG`,
  histograms aggregate avg plus an interpolated p95 computed in Rust;
  optional split by a strict-charset attribute key; unknown names 404).
  `/metrics` UI page with typed picker, group-by dropdown, line/area/bar
  toggle, interval and range controls.
- Topology: `GET /api/topology` (service/target nodes with runs/errors/avg
  aggregates from `service_name` and tumult's `resilience.target.name`
  attribute; edges from parent→child span joins and service→target calls;
  capped at 100 nodes). `/topology` UI page with a force-directed graph —
  node size by span count, services colored by error rate, click-through
  from a service to its traces.
- Grounded LLM narratives (`kronika_report::narrative`): a facts package
  built from the report's own KPI/table numbers goes to the LLM; only
  sentences whose numerals are grounded in those facts survive (percent
  matches `x` and `x/100` forms; 1% tolerance for rounding). Unreachable
  LLM, 30s timeout or a fully ungrounded reply leaves the digest unchanged.
  Wired into the daemon's report scheduler and `POST /api/reports/generate`.
  ADR 0002 updated: Phase 2 landed.

### Changed
- `EChart.svelte` accepts an optional click handler; ECharts registers the
  scatter and graph charts.

---

## [0.2.0] - 2026-07-28

### Added
- `kronika-api`: read-only JSON query API backing the UI, mounted on the
  daemon's HTTP server — `GET /api/overview` (KPI cards with value, delta vs
  the previous equal window and sparklines; experiments per day; target
  leaderboard; fault breakdown), `GET /api/timeseries` (any semantic metric
  as a bucketed series), `GET /api/experiments` + `/api/experiments/{id}`
  (outcome joined from tumult's `experiment.completed` log attributes; spans,
  correlated logs and metric points for the waterfall), `GET /api/dimensions`,
  `GET /api/metrics`, `POST /api/ask`, `GET /api/reports[/{name}]`. Every
  query runs on a fresh read-only connection inside `spawn_blocking`.
- `kronika_metrics::to_sql_bucketed` — compile a metric definition into a
  time-bucketed series query (integer-division buckets on `time_col`).
- Web UI (`web/`): SvelteKit 2 + Svelte 5 static SPA (adapter-static,
  `200.html` fallback) — Overview (KPI row, calendar heatmap, fault donut,
  target leaderboard), Experiments (URL-synced filters), experiment detail
  with the custom span waterfall (ruler, indented tree, status-coloured
  bars, click-through drawer with attributes, events and correlated logs),
  Ask (golden answers without an LLM; graceful setup hint when
  `{configured:false}`), Reports. ECharts tree-shaken to bar/heatmap/pie;
  hand-rolled near-black theme. `package-lock.json` committed.
- `kronikad` rust-embeds `web/build/` and serves the SPA on the HTTP port
  (fingerprinted assets cached immutably; non-API paths fall back to the app
  shell). Dockerfile gains a `node:22-bookworm-slim` web stage so the full
  UI ships in the one-command demo at `http://localhost:14318/`.
- Automatic reporting: `KRONIKA_REPORT_INTERVAL` (e.g. `1h`, off by default)
  makes the daemon render a metric digest per interval into
  `<db dir>/reports/report_<epoch>.html`; `/api/reports` lists them and the
  demo compose enables it with `1h`.
- `/api/ask` NL→SQL: curated golden question bank, LLM fallback through
  `kronika-ai`'s OpenAI-compatible client with the sql_guard pipeline
  (allow-listed tables, single SELECT, injected `LIMIT 500`), 30s LLM and
  15s query wall-clock bounds.

---

## [0.1.0] - 2026-07-28

### Added
- Scaffold: Rust workspace with six library crates and the `kronikad` daemon.
- `kronika-store`: embedded DuckDB store (bundled), schema v1 with wide
  ClickHouse-exporter-aligned tables (`spans`, `logs`, `metric_sums`,
  `metric_gauges`, `metric_histograms`, `import_batches`), `MAP` attribute
  columns, `experiment_runs` rollup view, single-writer + read-only reader
  model with `StoreLocked` mapping (tumult-analytics pattern, 0o700 dir).
- `kronika-otel`: pure OTLP → row translation promoting `resilience.*` and
  `service.name` attributes into materialized columns.
- `kronika-ingest`: OTLP/gRPC (`:4317`) and OTLP/HTTP (`:4318`, `/v1/*`,
  `/healthz`) servers funneling through a bounded single-writer channel;
  manual importers for CSV and tumult journal JSON.
- `kronika-metrics`: YAML semantic metric layer compiled to strictly
  identifier-validated SQL; starter definitions in `metrics/`
  (hypothesis_pass_rate, experiment_count, deviation_rate, mttr, coverage,
  action_duration_p95 placeholder).
- `kronika-report`: report model, self-contained HTML renderer, tokio
  interval scheduler.
- `kronika-ai`: Phase 1 groundwork — `Llm` trait, OpenAI-compatible client
  (Ollama default), SQL guardrail pipeline.
- `kronikad`: `serve` (default), `import <file>`, `report --metric <name>`.
- `web/` SvelteKit skeleton (hand-written; not installed), `docs/` (research,
  architecture, ADRs 0001–0002), optional otel-collector dev compose.
- Docker demo: the pinned tumult v2.18.0 release binary (fetched from GitHub
  releases, checksum-verified against `SHA256SUMS.txt` at image build) runs
  the real experiment suite in `demo/experiments/` — eight `.toon`
  experiments (six pass, one deviates, one fails; both rolled back) emitting
  genuine OTLP/gRPC into kronikad; HTML reports land in `demo-out/`. The
  synthetic `kronika-demo` generator remains as optional backfill behind
  `--profile synthetic`.
- `kronikad`: live `GET /report?metric=<name>` endpoint (DuckDB is
  single-process read-write, so reports against a running daemon must be
  served by the daemon); `report --out <file>`.
- `kronika-metrics`: rate terms accept AND-lists of equality conditions.
- `kronika-report`: dimensioned metrics render real breakdown tables; the
  headline KPI uses an ungrouped query.
- `kronika-otel`/`kronika-store`: promote the keys tumult actually emits
  (`resilience.experiment.title`, `resilience.plugin.name`) alongside the
  metadata-standard names; `metric_histograms` gains promoted-dim columns
  (idempotent `ALTER` for existing stores).

### Changed
- Semantic metrics retargeted at tumult's real wire emission:
  `hypothesis_pass_rate` and `deviation_rate` compute over the
  `tumult.experiments.total` / `tumult.hypothesis.deviations.total`
  counters; new `experiment_duration_s`, `experiment_coverage` and
  `action_duration_s`; the span-based `mttr`, `coverage` and
  `action_duration_p95` definitions remain for the synthetic profile.

### Roadmap
- Web UI data plumbing + span-waterfall component.
- Report delivery (email/webhook) and static chart rendering.
- Mosaic crossfiltering (Phase 2, pinned + wrapped), Perspective widget.
- AI phases: NL query → narrative digests → anomaly explanation → insights.
- Parquet lake export partitioned by date.
