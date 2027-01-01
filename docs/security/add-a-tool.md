---
title: How to add a tool
parent: Security
nav_order: 4
summary: "Add a script plugin of your own: the manifest, the lint, the digest in the tool policy, and a run"
---

# How to add a tool

When no tool of Tumult does the job, write a script plugin and let an
admin allow its folder. This page builds one small plugin from nothing to
a passing run.

```mermaid
flowchart LR
    accTitle: The way of a plugin of your own
    accDescr: You write the manifest and the scripts, run the lint, and the admin allows the folder with its digest. A run checks the digest, copies the files to a private folder and runs the step from that copy. A changed file stops the run until the admin allows the new files.
    write[Manifest and scripts] --> lint[Lint]
    lint --> allow[Admin: allow-plugin]
    allow --> file[("Tool policy: folder and digest")]
    file --> check{Digest the same?}
    check -->|yes| copy[Private copy] --> step[Step runs]
    check -->|no| stop[Refused until allowed again]
```

## Bundled or your own

| | A bundled script plugin | A plugin of your own |
|---|---|---|
| Where it lives | In the `tumult` binary | A folder an admin names |
| Needs an entry | No | `allow_plugins` with its digest |
| Read from | The binary, never from disk | Its folder, checked at each run and each step |
| Its checks | `plugins/lib/validate.sh`, bundled too | Only what is in its own folder |
| Same name as a plugin of Tumult, native or bundled | | Refused by `allow-plugin` and the loader; the plugin of Tumult runs |
| Linted in CI | Yes | Run the lint yourself |

## 1. Write the manifest

Every action and probe declares each argument it takes and each program
its script starts. A step that gives another argument is refused. A
script finds no other program, only the builtins of the shell.

```text
acme-spool/
├── plugin.toon
├── actions/
│   └── write-marker.sh
└── probes/
    └── spool-count.sh
```

`plugin.toon`:

```toon
name: acme-spool
version: 0.1.0
description: A marker and a count for the spool of the acme mailer

actions[1]:
  - name: write-marker
    script: actions/write-marker.sh
    description: Write a label and the time into a marker file
    programs[1]: date
    arguments[2]:
      - name: marker
        type: path
        required: true
        description: "The marker file, in the folder for files"
      - name: label
        type: text
        default: "tumult"
        pattern: "[a-z][a-z0-9-]{0,30}"
        description: "A word that says which run wrote the marker"

probes[1]:
  - name: spool-count
    script: probes/spool-count.sh
    description: Count the entries of the spool folder
    layer: grey
    programs[2]: ls,wc
    arguments[1]:
      - name: spool
        type: path
        required: true
        description: "The spool folder, in the folder for files"
```

### The fields of an action or a probe

| Field | What it means | Example |
|---|---|---|
| `name`, `script`, `description` | The function, its script in the folder, one line | `write-marker` |
| `arguments` | Each argument it takes, as below | |
| `programs` | Each program its script starts, by name | `programs[1]: date` |
| `layer` | Of a probe: where it looks from, `black` (outside), `grey` (told), `white` (inside) or `none`. See [Where a probe looks from](../guides/experiment-format.md#where-a-probe-looks-from). Left out, Tumult says "Not said" | `grey` |
| `on_a_service` | `listed`: a daemon or MCP server starts it only under a `service_functions` entry. Leave it out for a function that works only on its own target or folder | `listed` |
| `docker_socket` | `true` when the script gives the socket of Docker to a container, as with `docker run -v`. Where Docker is reached another way, such as over `tcp://`, a plan with the function is refused before anyone approves it. Leave it out for a script that only calls `docker` | `true` |
| `entry_names` | For the bundled functions only: a plugin of your own with it is refused. The argument whose value a `service_functions` entry names, as `plugin/function:<value>` | `pg_database` |

Mark a function `listed` when it drops data on purpose or loads the host
that runs it. See [Marked functions of your own](#marked-functions-of-your-own).

### The fields of an argument

| Field | What it means | Example |
|---|---|---|
| `name` | The name a step writes; the script reads `TUMULT_<NAME>` | `label` |
| `type` | `text`, `integer`, `number`, `boolean`, `duration`, `choice` or `path` | `text` |
| `required` | A step must give it | `true` |
| `default` | The value when a step gives none, as text | `"tumult"` |
| `pattern` | A regular expression the whole text must match | `"[a-z][a-z0-9-]{0,30}"` |
| `min`, `max` | The bounds of a number | `1`, `1000` |
| `values` | The words of a `choice` | `values[2]: TERM,STOP` |
| `target` | The kind of target it names: `host`, `host_port`, `address`, `address_list`, `container`, `namespace` or `url` | `host` |
| `reached_from` | `container` when the script reaches the target from inside the named container | `container` |
| `port_of` | The host argument whose port this one holds | `pg_host` |
| `absent` | What a step without this target reaches: `nothing`. `all` is for the bundled functions only: a plugin of your own with it is refused | `nothing` |
| `description` | One line | |

On a service, an argument with a `target` must match the
[`targets` list](tool-policy-file.md#targets) of the tool policy.

### What an argument can never be

| An argument cannot | Why | What to do |
|---|---|---|
| Name the program or image a plugin starts | An experiment would choose what runs | Name the program in `programs`. The operator sets an image in the environment of Tumult |
| Name a file outside the folder for files | A step would write or remove any file | Use `type: path`. The folder is `~/.tumult/files`, or `TUMULT_FILES_DIR` |
| Name a package to install | A script installs nothing, and Tumult installs only for [its own tools](install-programs.md) | Install the program on the host before the run |
| Be a value the manifest does not declare | The script would never check it | Declare it, with a type and a pattern |

## 2. Write the scripts

`actions/write-marker.sh`:

```sh
#!/bin/sh
set -eu
label="${TUMULT_LABEL:-tumult}"
marker="${TUMULT_MARKER}"
printf '%s %s\n' "$label" "$(date -u +%s)" > "$marker"
echo "marker written"
```

`probes/spool-count.sh`:

```sh
#!/bin/sh
set -eu
ls -1A -- "${TUMULT_SPOOL}" | wc -l
```

A `path` argument reaches the script as a full path inside the folder for
files. [Write a plugin](../plugins/authoring-guide.md#take-values-as-data)
says how to use a value as data.

## 3. Run the lint

The lint of the bundled scripts runs on any folder that holds a
`plugins` folder. Put your plugin in `<folder>/plugins/acme-spool`:

```console
$ python3 scripts/check-plugin-scripts.py --root <folder>
check-plugin-scripts: 2 finding(s)
plugins/acme-spool/plugin.toon:1: unread-argument: write-marker declares marker; its scripts never read TUMULT_MARKER
plugins/acme-spool/plugin.toon:1: unread-argument: write-marker declares label; its scripts never read TUMULT_LABEL
```

The first draft of `write-marker.sh` read both values only inside a
`printf` line, which the lint does not count as a read. With each value
copied to a variable first, as above:

```console
$ python3 scripts/check-plugin-scripts.py --root <folder>
check-plugin-scripts: 2 scripts, no finding
```

| The lint refuses | Example |
|---|---|
| `eval`, or `sh -c` with a variable in its code | `eval "$TUMULT_SPOOL"` |
| A `$TUMULT_*` value outside double quotes | `ls $TUMULT_SPOOL` |
| A value as the program, also through `env`, `timeout`, `xargs` or `find -exec` | `"$TUMULT_TOOL" --run` |
| A recursive remove, or `rmdir -p` | `rm -rf "$dir"` |
| A package manager, or a download that runs | `apt-get install`, `curl ... \| sh` |
| A pipe into a shell, or a login shell | `... \| sh`, `bash -lc` |
| Loading a file a variable names | `. "$TUMULT_LIB"` |
| A variable in the program text of awk, sed, perl or python | `awk "/$TUMULT_X/"` |
| A program named by its full path | `/usr/bin/ls` |
| A declared argument the scripts never read | `unread-argument` |

## 4. Allow the folder

The admin who owns the tool policy file allows the folder. The entry keeps
the folder and the digest of its files:

```console
$ tumult tools allow-plugin /srv/tumult/plugins/acme-spool --reason "acme mailer spool checks"
The tool policy ~/.tumult/tools.toon now allows the plugin 'acme-spool' in /srv/tumult/plugins/acme-spool with the tree 966948b68c4474645ab0a5d02dcef6768efec6a4ae0b8b501b78fe6a0b5f6f59.
It is for the runs you start with tumult. A server (tumultd, tumult-mcp) does not read this file: for its runs, run this command again with --policy <the file of the server>.
```

The command warns about each function that declares no program, and about
each `TUMULT_` argument a script reads that its manifest does not declare. It
writes the entry all the same: add what is missing, then run it again.

For the daemon or MCP, add `--policy` with the file of the operator. The
folder, each file and folder in it and each folder above it belong to you
or root, and no one else may write them:

```text
error: the plugin tree /srv/tumult/plugins/acme-spool may be changed by other users: the group or others may write /srv/tumult/plugins/acme-spool/probes; take that right away (chmod go-w /srv/tumult/plugins/acme-spool/probes)
```

```console
$ tumult discover --plugin acme-spool
Plugin: acme-spool (script; admin folder /srv/tumult/plugins/acme-spool, tree 966948b68c4474645ab0a5d02dcef6768efec6a4ae0b8b501b78fe6a0b5f6f59)

Actions:
  - write-marker: Write a label and the time into a marker file (takes: marker, label)

Probes:
  - spool-count [Told]: Count the entries of the spool folder (takes: spool)

Where a probe looks from:
  Outside (black box): it uses the service as a user or a neighbour does
  Told (grey box): it reads what the service, or the platform below it, says about itself
  Inside (white box): it sees the work inside the code, through traces
  Nothing: it does not look at the service
  Not said: the author did not say it. A step can, with the line layer: black, grey or white
```

![The Author page of Krönika with the action of a plugin of an admin folder in the catalog](../images/3.1.2/screenshots/author-admin-plugin.png)

## 5. Run it

```toon
title: The spool keeps its mail
method[2]:
  - name: mark-the-spool
    activity_type: action
    provider:
      type: script
      plugin: acme-spool
      function: write-marker
      arguments:
        marker: spool/marker
        label: drill-7
  - name: count-the-spool
    activity_type: probe
    provider:
      type: script
      plugin: acme-spool
      function: spool-count
      arguments:
        spool: spool
```

```console
$ tumult validate spool.toon
...
Tool policy: 2 steps run under an entry of the admin:
  step 'mark-the-spool' runs under an allow_plugins entry of the tool policy, added by ops-admin
  step 'count-the-spool' runs under an allow_plugins entry of the tool policy, added by ops-admin
...

Validation passed.
```

`tumult run spool.toon` ran both steps. The probe printed `3`: two files
that were there and the marker. The journal names the plugin:

```toon
tool_policy:
  admin_steps[2]: "step 'mark-the-spool' runs under an allow_plugins entry of the tool policy, added by ops-admin","step 'count-the-spool' runs under an allow_plugins entry of the tool policy, added by ops-admin"
  plugins[1]{name,origin,tree_sha256}:
    acme-spool,admin folder /srv/tumult/plugins/acme-spool,966948b68c4474645ab0a5d02dcef6768efec6a4ae0b8b501b78fe6a0b5f6f59
```

## What a run refuses

| You do | `tumult validate` says |
|---|---|
| Change a file of the plugin | `the plugin 'acme-spool' in the admin folder /srv/tumult/plugins/acme-spool changed: the tool policy lists the tree 966948..., the folder now has aa674c.... An admin allows the new tree with: tumult tools allow-plugin /srv/tumult/plugins/acme-spool` |
| Give a path out of the folder for files | ``argument `spool`: it must name a file inside the folder for files. The operator sets that folder in TUMULT_FILES_DIR (default: ~/.tumult/files)`` |
| Give a text the pattern refuses | ``argument `label`: it must match [a-z][a-z0-9-]{0,30}`` |
| Give an argument the manifest does not declare | ``argument `program`: acme-spool::write-marker has no such argument. It takes: label, marker`` |

Run `tumult tools allow-plugin` again after each change of the plugin.

## Marked functions of your own

A function of your plugin with `on_a_service: listed` runs on a daemon or
MCP server only under a plain `service_functions` entry. On a service,
`acme-spool` with `write-marker` marked is refused like this:

```text
Tumult starts nothing, because 1 step may not run:
  step 'mark-the-spool' uses acme-spool/write-marker, which this server runs only when it is listed. An admin lists each function that can do much harm. Ask an admin, who can list it with: tumult tools allow-function acme-spool/write-marker
```

The command the refusal names works for a plugin in an `allow_plugins`
folder of the file:

```console
$ tumult tools allow-function acme-spool/write-marker --policy /etc/tumult/tools.toon
The tool policy /etc/tumult/tools.toon now lets a run on a service start acme-spool/write-marker.
```

With it, `mark-the-spool` runs. Two forms of the manifest are for the
bundled functions only, and the loader refuses a plugin that uses one:

| Your manifest has | What happens |
|---|---|
| `on_a_service: listed` | Runs on a service under the plain entry `allow-function` writes |
| `entry_names` | The plugin is refused: take the value as a checked argument instead |
| A target with `absent: all` | The plugin is refused: leave `absent` out, or set it to `nothing` |

```text
the function purge of the plugin 'acme-spool' uses entry_names: it is for the bundled functions only. Mark the function on_a_service: listed and take the value as a checked argument
```

The lint finds both forms before the admin allows the folder:

```console
$ python3 scripts/check-plugin-scripts.py --operator <folder>/plugins/acme-spool
```

## Limits

- The private copy keeps the checked files from change during a run. It
  is not a sandbox: a script can read any file its user can read.
- A plugin that lists an interpreter, such as `sh` or `python3`, in
  `programs` can run any code with it. Allow it only when you trust it in
  full.
- A program is found only on the fixed system path, or on the folders of
  [`step_path`](tool-policy-file.md#step_path).

## Next

- [Write a plugin](../plugins/authoring-guide.md): the scripts in more depth
- [The tool policy file](tool-policy-file.md#allow_plugins)
