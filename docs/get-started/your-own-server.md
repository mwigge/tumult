---
title: Your own server
parent: Get started
nav_order: 2.5
summary: "From the program tumultd to your first approved run in the web UI, on your own machine and without Docker"
---

# Your own server

`tumultd` is one program. It holds the web UI, Krönika, the store of your
runs, and what runs them. This page starts it on your machine and ends with a
run that you approved. It takes about 10 minutes, and no Docker.

```mermaid
flowchart LR
    accTitle: From the program to a first approved run
    accDescr: Get the programs, make the first user, start the server and sign in. Bring a test, look at its dry run, ask for the run and approve it. Then read the evidence.
    get["Get tumultd"] --> admin["Make the<br/>first user"]
    admin --> start["Start it<br/>and sign in"]
    start --> bring["Bring a test"]
    bring --> dry["Dry run,<br/>then ask"]
    dry --> approve["Approve"]
    approve --> read["Read the<br/>evidence"]
```

## 1. Get the programs

On Linux with Intel or AMD. On ARM, write
`A=aarch64-unknown-linux-musl`:

```bash
A=x86_64-unknown-linux-musl
R=https://github.com/mwigge/tumult/releases
V=$(curl -sSLI -o /dev/null -w '%{url_effective}' $R/latest | sed 's|.*/||')
curl -sSLO "$R/download/$V/tumult-$V-$A.tar.gz"
curl -sSLO "$R/download/$V/tumultd-$V-$A.tar.gz"
curl -sSLO "$R/download/$V/SHA256SUMS.txt"
sha256sum --ignore-missing -c SHA256SUMS.txt
```

It must say `OK` twice. Then put the programs in a folder that is on your
`PATH`:

```bash
mkdir -p ~/.local/bin
tar xzf "tumult-$V-$A.tar.gz"
tar xzf "tumultd-$V-$A.tar.gz"
cp "tumult-$V-$A/tumult" "tumultd-$V-$A/tumultd" "tumultd-$V-$A/tumult-net-proxyd" ~/.local/bin/
export PATH="$HOME/.local/bin:$PATH"
tumultd --version
```

`install.sh` builds the CLI `tumult`, and not `tumultd`. From a clone you
build it yourself, with Node.js and Rust. The web UI comes first, as
`tumultd` takes it in:

```bash
(cd web && npm ci && npm run build)
cargo build --release --locked -p tumultd
export PATH="$PWD/target/release:$PATH"
```

## 2. Make the first user

```bash
tumultd create-admin
```

```text
created admin user: admin
one-time password: ...
this password must be changed on first login
```

It shows the password once. Do this while the server is off.

## 3. Start the server

```bash
TUMULT_ENVIRONMENT=dev tumultd
```

`TUMULT_ENVIRONMENT=dev` says that this is a test server. So you may approve
the runs you asked for. Without it another person has to, and the server
warns you at its start. In production, write the real name of the place.

After a few lines it says:

```text
Krönika is ready: open this address in a browser ... url.full="http://127.0.0.1:4318/"
```

Leave it running. It serves this machine only. Your data is in `~/.tumult/lake.duckdb`: the runs
you made with `tumult run` are there already.

Is a port in use? The demo and other collectors take the same ones. Choose
two others:

```bash
TUMULT_ENVIRONMENT=dev KRONIKA_OTLP_HTTP_ADDR=127.0.0.1:5318 KRONIKA_OTLP_GRPC_ADDR=127.0.0.1:5317 tumultd
```

## 4. Sign in

Open <http://127.0.0.1:4318/>. Sign in as `admin` with the one-time password,
choose a new password of 12 characters or more, and sign in with that one.

## 5. Bring a test

In a second terminal, let Tumult write a first test. It takes a file of its
own away and puts it back, so it can break nothing of yours:

```bash
tumult init
```

In Krönika:

1. Open **Author**, then **Open or paste your experiment file**.
2. Choose `experiment.toon`, and select **Validate & register**. Nothing
   starts.
3. Select **Dry run it now**.

![The file of tumult init, registered, with Dry run it now](../images/3.1.2/screenshots/own-server-file.png)

## 6. Ask for a run and approve it

1. Under **Environment**, `dev` is there already: the server told the page.
2. Select **Dry run**. It starts nothing. It shows each step, and what the run
   waits for.
3. Select **Start run**. The run now waits for a person.
4. Go down the page of the run to **Approval chain**, and select **Approve**.
   On this test server that person may be you.

![The dry run: who approves, Allow this test in dev, and the blast radius](../images/3.1.2/screenshots/own-server-dry-run.png)

The run starts at once. A few seconds later it says **passed**. Its page
is the evidence: each step, who asked, who approved, and the journal.

![The page of the run: passed, with its times and its steps](../images/3.1.2/screenshots/own-server-passed.png)

Do you not want to approve the same test each time? On the dry run, an admin
can [allow the test in dev](../guides/execution-bindings.md).

## 7. Test your own service

Change the steps in `experiment.toon` to your service: see
[Your first experiment](first-experiment.md). Then bring the file again, as in
step 5.

A server reaches only what an admin allowed. So it refuses the first health
check of your service, and says the command that allows it. On a server with no
tool policy file yet, pick a name for that file:

```bash
tumult tools allow-host localhost:8080 --policy ~/tumultd-tools.toon
```

Stop the server with `Ctrl`+`C` and start it with that file:

```bash
TUMULT_TOOL_POLICY=~/tumultd-tools.toon TUMULT_ENVIRONMENT=dev tumultd
```

You do this once. The server reads the file again for each run, so the next
`allow` command counts at once. A step that names a container or another
machine needs `tumult tools allow-target` in the same way: the refusal says
the command. All of them:
[The tool policy file](../security/tool-policy-file.md).

## 8. Send the runs of your terminal to the server

While the server runs, it alone writes the store. `tumult run` then needs two
settings, or it does not start:

| Setting | What it holds |
|---|---|
| `TUMULT_DAEMON_URL` | The address of the server |
| `TUMULT_DAEMON_TOKEN` | A token of a user with the role operator |

An admin makes the token. Open **Users** and go to **API tokens**. Type a
name, pick the user under **Owner**, and select **Mint token**. Krönika shows
the token once.

You are an operator? You can not make this token yourself: ask an admin for
one. Your user must be allowed in every environment.

```bash
export TUMULT_DAEMON_URL=http://127.0.0.1:4318
export TUMULT_DAEMON_TOKEN=kro_...
tumult run experiment.toon
```

It ends with `Ingested into persistent analytics store via daemon`, and the
run is under **Experiments**. A run you start this way needs no approval: it
runs on your machine, as you.

## When something stops you

| It says | What to do |
|---|---|
| `the lake at ... is in use by another Tumult process` | The server runs already. For `create-admin`, stop it first |
| `Address already in use` | Take two other ports: see [step 3](#3-start-the-server) |
| No one can approve this run | Start the server with `TUMULT_ENVIRONMENT=dev`. The run still waits, and you can approve it then |
| `may not run`, or a host or a target is not listed | An admin allows it: see [step 7](#7-test-your-own-service) |
| `'journal.toon' holds the result of an earlier run` | Add `--force` to replace that file, or `--journal-path` to keep it |
| You lost the password of `admin` | Stop the server. Make another admin with `tumultd create-admin --username admin2`, and reset the password on the page **Users** |

## Next

- [Allow a test](../guides/execution-bindings.md), so it needs no approval each
  time on a test server.
- [Write a DR test](../guides/dr-write-a-test.md): how long is your service
  away?
- [Platform walkthrough](../guides/platform-walkthrough.md): every page of
  Krönika.
- [Production deployment](../guides/production-deployment.md): systemd,
  Kubernetes, TLS and more users.
