# Your own modules
When a text to look for is not enough, a module is a program of yours, in any language. It receives the changes and answers with its findings. This page explains how to add one and approve it. [How to write one](writing-a-module.md) is in another.

```toml
[modules."company:review"]
command = "python3 security/review.py"
```

| Setting | What it is |
|---|---|
| `command` | What to run. It does not go through a shell: for arguments with spaces or symbols, write a list, `["python3", "security/review.py", "a b"]` |
| `files` | Other files or folders of the project that it needs, such as a library or a list of words. The ones in the command are already included |
| `in` | A folder or file, or a list of them: it only receives those. Without it, everything under review |
| `level` | `"block"`, `"warn"` or `"off"`, as in the other modules |
| `network` | A list of [sites](#limiting-its-network) that it can reach, such as `["api.example.com"]`, or `true` for the whole internet. By default, none |

### Limiting its network
```toml
[modules."company:review"]
command = "python3 security/review.py"
network = ["api.example.com"]
```

The module only reaches those names, over HTTPS on port 443. Everything else is refused: other names, addresses, another DNS server, a redirect to another site, or a name of the list that leads to this computer or to a local network. The review says what was refused, without what was sent. `curl`, Python and other programs that follow `HTTPS_PROXY` work [without changes](writing-a-module.md#using-the-network).

- **Each site is a full name.** `example.com` does not include `api.example.com`. There are no wildcards, ports, paths or IP addresses, and up to 20 names. Uppercase does not matter, a final dot is not accepted, and names with other letters are written as `xn--…`.
- **`network = true` is another thing:** the module reaches any public address.
- [What the limit does not cover](#what-a-module-can-still-do).

Its name has two parts, with lowercase letters, numbers and hyphens. `stardome:` is only for the official modules. Its findings are like the rest: they follow the profile, the exceptions (`rule = "company:review/no-eval"`) and the dismissals.

## Approving it
**It does not run until you approve it, on each computer.** Opening or reviewing a project runs nothing of it: the review is incomplete and says so.

```
stardome approve company:review
```

```
company:review

Where it comes from: the files of the base branch
What it runs: /usr/bin/python3 security/review.py
Program: /usr/bin/python3.13
Its files: security/review.py (1 KiB)
What it reads: the files under review
Network: no
Limits: isolated, without your home folder or your variables, 1024 MiB of memory, 256 processes and the time of the review
…
To approve exactly this:
  stardome approve company:review --confirm 3f0c9a…
```

- **You approve that exact content:** the command, the program, each of its files, the pinned version, what it reads and the network, with its list of sites. If anything changes, it stops running and asks again, saying what changed. The last five versions you approved keep working, so that going back or another branch does not ask again. `stardome revoke` withdraws them all.
- **An agent is told no, if it says that it is one.** A program that starts agents can set `STARDOME_AGENT=1` for them, and then `approve --confirm`, `revoke` and `add` refuse. It is a brake and not a guarantee: [an agent can get around it](#what-a-module-can-still-do).
- **It is saved outside the project,** in the data folder of Stardome, and for this project only. Nothing in a repository can approve a module.
- **The version of the base branch runs,** also its files. A change cannot touch the module that reviews it.

## From Git
```
stardome add user/module
```

It brings `github.com/user/module`, writes its exact commit in `stardome.toml` and runs nothing: no hooks, submodules or filters. `--commit` chooses another one. Then it is approved like the others, and shows where it comes from.

```toml
[modules."user:module"]
from = "user/module"
commit = "8f2e…"
```

Whoever gets the project later brings the missing ones with `stardome add`. A review never downloads anything. What was brought is checked against its commit every time.

## What limits it
It runs isolated, without your home folder, the rest of the project, your variables or, unless you allow it, the network, and [with limits](writing-a-module.md#where-it-runs) of time, memory, processes and size of its answer. Nothing it starts stays alive. Only Linux allows this, with `bubblewrap` and `systemd`, also in WSL; `network = true` needs `passt` too, and a list of sites does not. **Without isolation it does not run:** on macOS and Windows, or if something is missing, the review is incomplete and says why.

What it answers is not trusted: its text is cleaned and always says which module it comes from, it cannot name rules of others or files it was not given, and an odd answer makes the review incomplete.

## What a module can still do
- **A module can lie:** keep a problem quiet or make one up. Approve only what you would run yourself.
- **There is no way to know everything a command runs.** It can use any program installed in the system, which is not part of the approval, and take as code the files it reviews, such as the settings of a linter. If it does, the change under review could change its answer, but not leave the isolation.
- **With `network = true`, it can send away the code it receives,** and run what it downloads.
- **With a list of sites, it can still send it to them.** Whoever is behind those names receives what the module sends. The name is checked at the start of each connection, but the rest is encrypted and Stardome does not open it: if the same server or network of servers also has sites of others, the module could reach them through it. A site that lets anyone upload or publish something, such as a code host, is a way out too. Choose names that only serve what you expect.
- **Whoever can write in your data folder can approve.** So can an agent that runs as you, without isolation, if it uses `stardome approve`, also with `STARDOME_AGENT`: it only has to remove it. The day it is approved, each review says so.
- The isolation depends on the kernel of the system.
