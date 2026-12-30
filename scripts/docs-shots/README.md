# Docs pictures

One command takes the pictures of the docs and puts them in the pages:

```bash
scripts/docs-shots/shoot.sh all
```

It DELETES ALL THE DATA of the stack of `make demo`. Each part also runs
alone:

| Command | What it does | Needs |
|---|---|---|
| `shoot.sh check` | Checks the whole list, with no stack | Python |
| `shoot.sh docs` | Krönika with data of its own, on loopback ports | The image of `make demo`, or `DOCS_SHOTS_BIN` |
| `shoot.sh mock` | The pages with a mocked API (`web/docs-shots`) | Node |
| `shoot.sh demo --reset` | A new stack of `make demo`, its labs and its Tour | Docker, `LAB_BROWSER_PYTHON` |
| `shoot.sh put` | Puts the pictures in the docs | Python |
| `shoot.sh cast` | Records the terminal demo of the landing page and `/watch` | As `docs` |

The pictures go to `docs-shots-out` first (`DOCS_SHOTS_OUT`). Nothing in
`docs/` changes before `put`. Look at them, then put them.

## The list

`shots.json` lists every picture of `docs/images/3.*/screenshots`, and every
one that a page still asks for. The state of a picture comes from the docs:

| State | When |
|---|---|
| to come | The file is not there. A page has `<!-- Screenshot to come: <file>, <what it shows>. -->` |
| old | The entry has `old`, with the reason |
| right | The file is there and its entry has no `old` |

A pass takes what is to come and what is old. `DOCS_SHOTS_ALL=1` takes the
right ones too. `python3 scripts/docs-shots/shots.py list` prints the list as
a table: page, address, user, theme, size, data and alt text.

An entry holds:

| Key | Meaning |
|---|---|
| `name`, `file_in_docs` | The name, and the path when it is not in `docs/images/3.0/screenshots` |
| `group` | When it is taken, and which data it needs: see `groups` |
| `by` | `page` (the default), `terminal`, `proof` (a walk of `scripts/proof` or `labs/journey`) or `mock` |
| `old` | Why the picture there is no longer right |
| `route`, `base`, `file`, `after` | The page: an address of Krönika, or of the labs with `"base": "labs"`, a file of the work dir, or the page of an entry before it |
| `user`, `theme`, `height` | Who is signed in (`none` for nobody), `dark`, and the height. The width is 1440, at two pixels each |
| `steps`, `shows`, `crop`, `may` | What to do first, what must show, one part of the page only, and the states that may show. `shoot.mjs` says more |
| `run`, `prepare`, `between`, `tail`, `alone`, `lake` | The commands of a terminal picture. `cast.py` says more |
| `depends` | A change still under way that the picture shows. `DOCS_SHOTS_WAITING=skip` leaves these out, `only` takes these alone, the right ones too |
| `made` | Texts that a page puts together, so no source has them whole |

## What stops a wrong picture

A picture fails when it does not show what `shows` says, when it shows a
sign in, an error, a loading or an empty state that `may` does not name (a
walk asserts the state of its page itself), or
when its page holds a token, a password, an email address or a path of this
machine (`private.json`). It is then `<name>.failed.png`, the pass goes on
and ends with an error, and `put` leaves the place in the docs alone.

`check` finds a wrong list before any stack runs: a comment with no entry, a
picture with no entry, an address that is no page, an id, a test id or a
text that no source has, two entries with one file, and a walk that takes no
such picture.

## The data

- `docs`: `stack.py` starts `tumultd` with a lake, a tool policy and tokens
  of its own, runs the seed of `make demo`, then `group_docs` and
  `group_late` of `data.py`. It never reads or writes your own lake. The
  tokens go with the work dir. For the group `signals` it starts `tumultd`
  again with the stand-ins for PagerDuty and incident.io connected, and sends
  three alerts.
- `demo`: `demo.py` walks the labs and approves each run of the Tour as
  `admin`. Three walks are the proofs of the labs, run by `lab.py` with the
  look of the docs pictures. Everybody signs in with `DEMO_PASSWORD` of
  `.env`, which is `admin` in a new demo.
  The group `story` needs the incident stand-ins, so start with them:
  `COMPOSE_PROFILES=incident-stand-ins scripts/docs-shots/shoot.sh demo --reset`.

## Take one picture again

```bash
scripts/docs-shots/shoot.sh docs approvals
scripts/docs-shots/shoot.sh demo tour
```

`docs` takes names, and `demo` takes groups. The last pictures of the
groups `tour` and `evidence` show a run that an earlier entry of `tour` makes:
take them with `DOCS_SHOTS_ALL=1`. An entry with `after` brings the
ones before it. `DOCS_SHOTS_KEEP=1` keeps the daemon of `docs` up.
