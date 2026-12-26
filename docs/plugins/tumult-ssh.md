---
title: tumult-ssh
parent: Plugins
nav_order: 3
---

# tumult-ssh

Run a command on another host over SSH. A step runs on the machine that
runs Tumult, so this native plugin is how a step reaches another host.

```mermaid
flowchart LR
    accTitle: A step that runs a command over SSH
    accDescr: Tumult connects to the host, checks its host key, logs in with a key or the SSH agent, runs the command and reads back its output and exit code.
    step[Step in tumult] -->|connect, check host key| host[Remote host]
    host -->|stdout and exit code| step
```

## Run a command

```toon
method[1]:
  - name: restart-the-database
    activity_type: action
    provider:
      type: native
      plugin: tumult-ssh
      function: execute
      arguments:
        host: db-primary.example.com
        user: ops
        key_file: /home/ops/.ssh/tumult_ed25519
        command: systemctl restart postgresql
```

The arguments of `execute`:

| Argument | Default | What it does |
|---|---|---|
| `host` | required | The host to connect to |
| `user` | required | The user to log in as |
| `command` | required | The command to run |
| `port` | `22` | The SSH port |
| `key_file` | the SSH agent | A private key. Without it, Tumult asks the agent that `SSH_AUTH_SOCK` names. |
| `host_key_policy` | `verify` | How to check the host key, see below |
| `connect_timeout_s` | `30` | Seconds to wait for the connection, 1 to 3600 |
| `command_timeout_s` | `60` | Seconds to wait for the command, 1 to 3600 |

The output of the command is the result of the step. A command that exits
with another code than 0 fails the step, with that code and its stderr.

## Allow a command first

A command on another host can do anything there, so no command of
`execute` runs on its own. You allow each one, exactly as the step sends
it. This holds for `tumult run` in your terminal too.

`examples/ssh-remote.toon` has three steps. Start the SSH server of the
lab and get its key, allow the three commands, then run it:

```bash
make up-targets
make ssh-key
tumult tools allow-step examples/ssh-remote.toon ssh-check
tumult tools allow-step examples/ssh-remote.toon ssh-uname
tumult tools allow-step examples/ssh-remote.toon ssh-cpu-stress
tumult run examples/ssh-remote.toon
```

Each command writes one entry to `~/.tumult/tools.toon`, or to the file you
give with `--policy`. The entry holds the host, the port, the user, the key
file and the command. Change one of them in the step, and it needs a new
entry. Without an entry the run starts no step and says, for each step:

```text
step 'ssh-check' runs a command on another machine. Tumult does that only for a command an admin allowed, with the same user, port, key file and check of the host key. Ask an admin, who can allow it with: tumult tools allow-step examples/ssh-remote.toon ssh-check
```

The template `ssh-stress` needs the same for its steps `ssh-check`,
`ssh-cpu-stress` and `ssh-verify-reachable`.

## Run a bundled tool on the host

`run_tool` runs one action or probe of a bundled script plugin on the
other host. Tumult sends the script over the connection, so you copy
nothing there. The host needs the programs of the tool, such as
`stress-ng` here.

```toon
method[1]:
  - name: load-the-cpu-of-the-app-host
    activity_type: action
    provider:
      type: native
      plugin: tumult-ssh
      function: run_tool
      arguments:
        host: app-01.example.com
        user: ops
        plugin: tumult-stress
        function: cpu-stress
        arguments:
          workers: 2
          timeout: 30
```

`run_tool` takes the arguments of `execute` but `command`, and three more:

| Argument | Default | What it does |
|---|---|---|
| `plugin` | required | A bundled script plugin, such as `tumult-stress` |
| `function` | required | An action or a probe of that plugin |
| `arguments` | none | The arguments of the function, by name |

It always checks the host key: `accept-any` is refused. In your terminal,
a step with the SSH agent and `verify` needs no entry in the tool policy.
A step with a `key_file` or `trust-on-first-use` needs one, written by
`tumult tools allow-step` as above.

## On the daemon and the MCP server

A run there uses the SSH identity and the known hosts of the service. So
each SSH step needs an entry in the tool policy that names its host, its
user and its port, also a step that runs a bundled tool. An unlisted host
is refused before Tumult connects. The admin adds the entry with:

```bash
tumult tools allow-step <experiment file> <step name> --policy <file>
```

## Host keys

| Policy | What it does |
|---|---|
| `verify` | Checks the key against `~/.ssh/known_hosts` of the user that runs Tumult. An unknown or a changed key fails the step. |
| `trust-on-first-use` | Writes an unknown key to `known_hosts` the first time, then checks it |
| `accept-any` | Checks nothing. Use it only for a throwaway lab host. |

## Keys

Use an Ed25519 key, or an ECDSA key (P-256, P-384 or P-521). The key file
must be readable by its owner only (mode `0600`). A `key_file` with a
passphrase does not work: load that key into the SSH agent instead.

```bash
ssh-keygen -t ed25519 -f ~/.ssh/tumult_ed25519
```

RSA keys do not work. Tumult builds its SSH library without RSA, because
the `rsa` crate has a timing flaw with no fix
([RUSTSEC-2023-0071](https://rustsec.org/advisories/RUSTSEC-2023-0071)).

## Next

- What a step may run, and who allows it: [What an experiment may run](../security/what-an-experiment-may-run.md).
- Use the SSH code from Rust: the [crate README](https://github.com/mwigge/tumult/blob/main/tumult-ssh/README.md).
