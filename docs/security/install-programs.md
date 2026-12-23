---
title: Install the programs of a tool
parent: Security
nav_order: 4.5
summary: "How Tumult installs the programs its own tools need, who may decide it, and the package of each program"
---

# Install the programs of a tool

A tool of Tumult starts programs such as `stress-ng`. When one is missing,
the run is refused before its first step, and the text gives the command:

```text
the function tumult-stress/cpu-stress needs the program stress-ng, and Tumult did not find it in the system folders of the steps. Install it with: tumult tools install tumult-stress/cpu-stress
```

## Who decides

```mermaid
flowchart TD
  accTitle: Who may decide that a package is installed
  accDescr: A person with a shell runs tumult tools install and says yes. An operator lists an environment under install_in in the tool policy file. Both lead to the table of packages in the binary, and then to the package manager of the system. An experiment, an MCP call and an API request never decide it.
  person["A person: tumult tools install"] --> table["The table of packages in the binary"]
  operator["An operator: install_in in the tool policy"] --> table
  table --> manager["The package manager of the system"]
  exp["An experiment, an MCP call, an API request"] -.->|never| table
```

## By hand

```console
$ tumult tools install tumult-stress/cpu-stress
tumult-stress/cpu-stress needs: stress-ng
Packages of apt: stress-ng
Command: apt-get update && apt-get install --yes --no-remove --no-install-recommends -- stress-ng
Run it? [y/N]:
```

| You want | Do |
|---|---|
| Every program of a plugin | Name the plugin: `tumult-stress` |
| The load tools | Name `k6` or `oha` |
| Only to see the command | `--dry-run` |
| No question, in a script | `--yes` |

It needs root. Homebrew needs the user who owns it, and refuses root.
Without the rights Tumult prints the command and ends with an error. It
never starts `sudo` and never asks for a password. It installs what it
showed, and no other package that is missing by then.

On Arch, bring the system up to date first (`pacman -Syu`): Tumult does not
refresh the package lists there, as that alone can break other programs.

## In a run

An operator lets the runs of one environment install by themselves:

```toon
install_in[1]: test
```

| Rule | Why |
|---|---|
| Off without the list | Nothing is installed by surprise |
| A name that [counts as production](../architecture/runs-and-approvals.md#which-names-count-as-production) is refused with the file | The risk tiers use the same rule |
| Nothing is installed when the target of the experiment, or `TUMULT_ENVIRONMENT` of Tumult itself, counts as production | A run can not call a production host a test |
| The shared load of a GameDay follows its experiments: with one target in production, nothing is installed for the load | The load runs against that target |
| The daemon takes the environment of the request, and `dev` when it names none | The dry run answers the same, and the approval binds it |
| The CLI takes `TUMULT_ENVIRONMENT` | The `target.environment` of a file decides nothing |
| A direct run over MCP installs nothing | It has no environment. A run that MCP asks the daemon for follows the daemon |

The packages go in before the load, the steady state and the first fault. If
one fails, no step runs. In a GameDay on the CLI they all go in before the
first experiment. In a campaign of the daemon each run installs its own.

The dry run and the approval page list each package. One more, or another
one, voids the approval. A package that is there by now voids nothing. A
program that goes missing after the approval refuses the run.

The journal keeps the name, the version, the package manager and who asked,
under `tool_policy.packages`. The audit trail of a daemon run gets
`packages_installed`, also when the run then can not start or is stopped
half way. The error names the packages too.

## What it can never do

- Install a name that is not in the table below. An experiment, a call or a
  plugin of your own adds none.
- Add a source, skip the check of a signature, or remove a package.
- Install what a package only recommends.
- Install a container engine. An engine that is new holds no container of
  yours, and runs a daemon as root. Get the Docker client by hand where the
  table says `none`.
- Take a package manager from the `PATH` of the caller, or give it a
  variable of the caller. Set a proxy in the files of the package manager.
- Install on a remote host. Before the first step of a run, Tumult looks on
  the host of each `run_tool` step. When a program is missing there, the
  run is refused with the command to run on that host.
- Install in a container with a read-only root. The text then says that the
  image does not hold the program.

## A stop, and two installs at once

A stop of the run ends the package manager and every process of its group.
One that does not end in ten seconds is killed. A process that made a
session of its own, such as a service, is not in the group and goes on. The
package manager may then ask you to repair it, as `dpkg --configure -a`
does.

One install runs at a time. The others wait for the lock, 15 minutes at
most, and the log says so. The lock is `/run/tumult-install.lock`, which only
root may open. For Homebrew it is the `brew` program.

## The packages

`none` means that the package manager has no such package. The refusal then
says where to get the program. The table is `tumult-plugin/packages.csv`, and
a test checks this page against it.

| Tools | Programs | apt | apk | dnf | pacman | brew |
|---|---|---|---|---|---|---|
| Most script plugins | `podman` | none | none | none | none | none |
| Most script plugins | `docker` | none | `docker-cli` | `docker-cli` | none | `docker` |
| Most script plugins | `cat`, `cp`, `cut`, `date`, `dd`, `df`, `dirname`, `du`, `head`, `mkdir`, `mktemp`, `mv`, `rm`, `rmdir`, `sleep`, `tail`, `touch`, `tr`, `uname`, `wc` | `coreutils` | `coreutils` | `coreutils` | `coreutils` | none |
| Most script plugins | `sha256sum`, `timeout` | `coreutils` | `coreutils` | `coreutils` | `coreutils` | `coreutils` |
| Most script plugins | `sh` | `dash` | `busybox-binsh` | `bash` | `bash` | none |
| Most script plugins | `awk` | `mawk` | `gawk` | `gawk` | `gawk` | `gawk` |
| `load:` with k6, `tumult-loadtest` | `k6` | none | none | none | none | `k6` |
| `load:` with oha | `oha` | none | none | none | `oha` | `oha` |
| `tumult-db-mysql` | `mysql` | `default-mysql-client` | `mariadb-client` | `mariadb` | `mariadb-clients` | `mysql` |
| `tumult-db-postgres` | `pg_dump`, `pg_isready`, `pg_restore`, `psql` | `postgresql-client` | `postgresql17-client` | `postgresql` | `postgresql-libs` | none |
| `tumult-db-postgres`, `tumult-loadtest`, `tumult-network`, `tumult-pumba` | `sed` | `sed` | `sed` | `sed` | `sed` | none |
| `tumult-db-redis` | `redis-cli` | `redis-tools` | `redis` | `redis` | `valkey` | `redis` |
| `tumult-db-redis`, `tumult-kafka`, `tumult-network`, `tumult-pumba` | `grep` | `grep` | `grep` | `grep` | `grep` | none |
| `tumult-kafka` | `kafka-broker-api-versions`, `kafka-consumer-groups`, `kafka-topics` | none | none | none | none | `kafka` |
| `tumult-kafka` | `kafka-broker-api-versions.sh`, `kafka-consumer-groups.sh`, `kafka-topics.sh` | none | none | none | `kafka` | none |
| `tumult-kafka` | `ip` | `iproute2` | `iproute2-minimal` | `iproute` | `iproute2` | none |
| `tumult-kafka`, `tumult-network` | `tc` | `iproute2` | `iproute2-tc` | `iproute-tc` | `iproute2` | none |
| `tumult-kafka`, `tumult-network` | `iptables` | `iptables` | `iptables` | `iptables-nft` | `iptables` | none |
| `tumult-kafka`, `tumult-process` | `pgrep` | `procps` | `procps-ng` | `procps-ng` | `procps-ng` | none |
| `tumult-loadtest`, `tumult-rehearsal`, `tumult-timewarp` | `setsid` | `util-linux` | `util-linux-misc` | `util-linux` | `util-linux` | none |
| `tumult-net` | `kill` | `procps` | none | `util-linux` | `util-linux` | none |
| `tumult-network` | `dig`, `nslookup` | `bind9-dnsutils` | `bind-tools` | `bind-utils` | `bind` | `bind` |
| `tumult-network` | `host` | `bind9-host` | `bind-tools` | `bind-utils` | `bind` | `bind` |
| `tumult-network` | `ping` | `iputils-ping` | `iputils-ping` | `iputils` | `iputils` | none |
| `tumult-network` | `getent` | `libc-bin` | `musl-utils` | `glibc-common` | `glibc` | none |
| `tumult-process`, `tumult-rehearsal` | `ps` | `procps` | `procps-ng` | `procps-ng` | `procps-ng` | none |
| `tumult-pumba` | `pumba` | none | none | none | none | `pumba` |
| `tumult-rehearsal` | `find` | `findutils` | `findutils` | `findutils` | `findutils` | none |
| `tumult-stress` | `stress-ng` | `stress-ng` | `stress-ng` | `stress-ng` | `stress-ng` | `stress-ng` |
| `tumult-timewarp` | `openssl` | `openssl` | `openssl` | `openssl` | `openssl` | none |

## Next

- [The tool policy file](tool-policy-file.md#install_in)
- [Programs in the tumult image](../plugins/index.md#programs-in-the-tumult-image)
