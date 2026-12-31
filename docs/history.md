# History and guidelines
Stardome can remember which failures repeat and suggest a short guideline for the agents, so that they avoid them from the start. It is off until you turn it on, and everything stays on your computer:

```
stardome history on
```

From then on, each `stardome check --changes` notes what it finds. Turning it on or off counts for all your projects.

```
stardome history                      shows what repeats in this project
stardome history --all                the same for every project
stardome history --format json        exports everything that is kept
stardome history delete               deletes the history of this project
stardome history delete --all         deletes the history of every project
stardome history off                  stops noting; what was there stays
```

`--project <id>`, with the id that `stardome history --all` shows, chooses a project whose folder is no longer there.

## What is kept
For each change reviewed:
- The day of the first and last review, and which modules worked.
- The rules that gave findings, with their severity, how many there were and the day.
- The agent and the model, if whoever runs the review says so with `--agent` and `--model`.
- To recognise the same change next time, a digest of the name of the branch and of the base commit.

For each project, its path and what you decided about each guideline.

**What is not kept:** code, secrets, messages, names of files or branches, or the `id` of the findings, which would let someone check whether they guessed a short password. The rules are kept by name, and that includes [your own](own-rules.md).

| System | Folder |
|---|---|
| Linux | `~/.local/share/stardome/history`, or the one in `$XDG_DATA_HOME` |
| macOS | `~/Library/Application Support/stardome/history` |
| Windows | `%LOCALAPPDATA%\stardome\history` |

It keeps the last 500 changes of each project and the 200 projects used most recently. All the worktrees of a repository are one project.

## How it counts
- **A change is a branch.** Reviewing it many times, moving its code or bringing it up to date with the base branch does not count anything twice. If you work directly in the main branch, each new base commit starts another change: each push or, with `--base`, each commit you compare with.
- **Only what the change introduces.** Findings that were already there, that are dismissed or that are in [files that Git ignores](usage.md#settings-that-git-ignores) are not noted. Neither is a review of the whole project.
- **A failure that is fixed and comes back counts again.** If one is fixed and another of the same rule appears between two reviews, they are taken for the same.
- **If the history fails, the review goes on** and says so.

## Guidelines
`stardome guidelines` suggests one when its failure appears in at least 3 of the last 50 changes of the project. They come from a [short list](../data/guidelines.toml) kept and reviewed in this repository, with a fixed text: no AI writes them when they are suggested. Your own rules have none.

```
stardome guidelines accept handle-errors
```

This writes nothing yet. It shows the files, the line and the exact text, and gives the command to accept it, with a code. If any of those files changes in the meantime, the code no longer works and you have to look again.

- **Where it is written:** in the root of the project, in `AGENTS.md` and `CLAUDE.md`, and in `GEMINI.md` if it exists. A file that already brings in `AGENTS.md`, with `@AGENTS.md` or because it links to it, is left out. `--file`, once or more, chooses them.
- **What was there is not touched.** Guidelines go together in a section of their own. Stardome does not write through links.
- **It reaches the agents like any other change:** commit it. The next review reports it as a change in the instructions of the agent.
- **`stardome guidelines reject <id>`** stops suggesting it in this project. **`stardome guidelines remove <id>`** takes it out of the files of this folder, if nobody has edited its line, and does not suggest it again. Both can be accepted later.

## Whether it works
After accepting a guideline, `stardome guidelines` compares in how many changes the failure appeared before and after:
- With fewer than 10 changes on either side, it says that it cannot be compared yet.
- If the difference could be chance (Fisher's exact test, 5%), it says that too.
- If it goes down, that does not prove that the guideline is why: the agent, the model or the kind of work may have changed. A guideline is also suggested when things are going badly, so some improvement is to be expected without it. It says when the agents or models are not the same.
- Changes count as "after" from the moment you accept it, even if their branch does not have the guideline yet.

## What it cannot prevent
Nothing in the project turns the history on, accepts a guideline or changes what was noted, and a guideline that someone writes by hand does not count as accepted. But a program that runs as you and outside any isolation, agents included, can do what you do: run these commands or edit the folder of the history. The code to accept is there so that you see what is written, not to stop a program. To prevent it, run the agents isolated from your data folder. Whoever can write in `.git` can also make a project pass for another one.

## From another program
`stardome history --format json` gives `on`, `folder`, `projects` and `mistakes`, the histories that could not be read. Each project has:
- `id`, `path` and `reviewed`, the number of changes. `few` says that they are too few to conclude anything.
- `rules`: each `rule` with its `name`, `module` and `severity`, in how many `changes` it appeared out of `of`, how many `findings`, whether it `repeats` enough for a guideline, and the same for each of its `authors`, with `agent`, `model` and its own `few`.
- `changes`: everything that is kept of each one.

`stardome guidelines --format json` gives `on`, `project`, `reviewed` and `guidelines`. Each one has:
- `id`, `state` (`suggested`, `accepted` or `rejected`), `text`, `reason`, `rules`, `changes`, `of` and `decided`, the day.
- `files`: where it is written now, in this folder.
- `effect`, if it is accepted: `trend` (`few`, `unclear`, `lower` or `higher`), `before` and `after` with `changes` and `of`, `sameAuthors`, and a `text` ready to show.

`stardome guidelines accept <id> --format json` gives what would be written: `changes`, each with `file`, `creates`, `line` and `adds`, and the `code` for `--confirm`. With `--confirm`, and in `reject` and `remove`, it gives the new `state`, the `files` it changed and a `text`.

Agent and model names are kept as they are sent, up to 60 characters. Use always the same ones: they are compared as they are.
