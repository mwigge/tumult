---
title: Message standard
parent: Reference
nav_order: 5.5
summary: "How a message of Tumult is written: what happened, why, and what to do next, with five messages before and after"
---

# Message standard

A message is an error, a refusal, a warning, or the text of an empty page.
This page says how to write one. It is for the CLI, Krönika, the MCP server,
the installer and the demo.

## The reader

Write for a person who has used a terminal and has never used Tumult. They
do not know the words of chaos engineering, and English is their second
language.

## What a message says

Say three things, in this order:

1. **What happened**, in the words of what the reader did.
2. **Why**, in one short sentence.
3. **What to do next**: one command to copy, or one place to click.

```mermaid
flowchart LR
  accTitle: The three parts of a message
  accDescr: A message says what happened, then why, then what to do next. A long detail, such as the line of another program, comes last.
  what["What happened"] --> why["Why"] --> next["What to do next"]
  next -.-> detail["The detail, last"]
```

## The rules

- Use short sentences and plain words. No blame, no jokes, no exclamation
  marks.
- Use the names of the reader: their file, their step, their target. Do not
  start with the name of a type, a crate or a field.
- Put one problem in one sentence. When many things are wrong, list them,
  the first to fix first.
- The next step must be true for this reader. Do not tell an operator to do
  what only an admin can do. Say whom to ask.
- Run every command that a message tells the reader to type.
- Do not promise what the code does not do.
- Keep the line of another program, such as Docker or psql, after your own.
- Do not add a name, a path or a host for a reader who may not see it. The
  text of a wrong password is the same for a user that does not exist.

## One text, one place

The CLI, the API, the MCP server and Krönika show the same text for the same
refusal. It is written once, next to the rule, and the others show it. The
words of the tool policy are in `tumult-core/src/tool_policy/words.rs`, and a
test holds that each of them has a what, a why and a next step.

Only the next step may differ, where another one is true. `tumultd` adds its
own tool policy file to the command of the admin, as `tumult tools` writes the
file of the CLI without it.

You may change the words. Do not change what a program reads: the name of a
rule such as `tool.process_not_listed`, the name of an event, an exit code or
the name of a JSON field.

## Five messages, before and after

| When | Before | After |
|---|---|---|
| The file is not there | failed to read experiment file: experiment.toon: No such file or directory (os error 2) | there is no file 'experiment.toon'. ... For a first experiment of your own: tumult init |
| A field has a typing error | Deserialization error: unknown field `methods`, expected one of ... | the experiment has a field that Tumult does not know: 'methods' (line 3). Did you mean 'method'? |
| A step starts a program of its own | a process step runs only under an exact allow_steps entry of the tool policy | step 'shop-health' starts a program of its own. Tumult runs only the tools it provides and the programs an admin allowed. |
| A run fails | Status: Failed | Why: 1 step did not go as the experiment expects, then the step and its reason |
| Krönika is off | Failed to load runs: TypeError: Failed to fetch | Krönika does not answer. Check that it runs and that you are online, then load the page again. |

## Next

- [UI standard](ui-standard.md): how Krönika shows an error or an empty page.
- [What an experiment may run](../security/what-an-experiment-may-run.md):
  the rules behind the refusals.
