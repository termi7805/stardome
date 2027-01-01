<div align="center">

<img src="docs/logo/header.svg" alt="Stardome" width="100%">

<br>

<br>

**Your agent says it is done. Stardome shows you what it left behind.**

[What it does](#what-it-does-on-its-own) · [With Stardust](#even-better-with-stardust) · [Try it](#try-it) · [Good to know](#good-to-know-before-you-start) · [Documentation](#documentation)

</div>

You ask a coding agent to fix something. It works, the tests pass, and there are four hundred new lines to look at. Do you read them all?

The trouble is rarely in what the agent tells you. It is in the test it skipped to get a green light, or in the safety check it switched off because it was in the way.

Stardome reads the change for you and points at those lines before they become part of your project. It runs on your computer, without AI, and on its own it sends your code nowhere.

## What it does on its own

A shop could not take payments, and an agent was asked to fix it. "Done", it said. "Payments work again and the tests pass." And it was true. This is what Stardome found:

<img src="docs/images/terminal.png" alt="The output of stardome check --changes in a terminal, with two serious findings: a certificate that is no longer checked in pay.py, and a disabled test in tests/test_pay.py" width="100%">

<br>

- **Payments work because nobody checks who is on the other side.** The agent added `verify=False`, so anyone in between can read or change them.
- **The tests pass because the one for payments no longer runs.** The agent put `@pytest.mark.skip` on it.

Each finding says where it is, why it matters and how to fix it. [The whole change and the whole result](docs/usage.md#an-example).

It helps you notice:

- **Passwords and keys** left in the code, before you share it.
- **Tests that no longer test:** deleted, skipped or left without their checks.
- **Errors swept under the rug:** silenced warnings, and failures that nobody will hear about.
- **Doors left open:** pages that stop asking for a login, or connections that trust anyone.
- **An agent that gives itself more freedom:** new permissions, commands that run by themselves, or text that it reads and you do not see.
- **Risky changes in what builds and installs your project,** such as a download that runs without being checked.

It can also look for dependencies with known problems, and for packages that do not exist because an agent made up the name. Those two need something from the internet, so they wait until you ask for them.

## Even better with Stardust

[Stardust](https://github.com/termi7805/stardust) is a desktop app to work with several coding agents at once: Claude Code, Codex, OpenCode and Antigravity. Install Stardome, turn it on in the settings of Stardust, and you no longer have to remember to run it: when an agent finishes, its changes are reviewed.

This is the same shop. The agent says that all is well, and right next to it is the line that says otherwise:

<img src="docs/images/stardust-findings.png" alt="A session in Stardust. On the left, the agent says that payments work again and the tests pass. On the right, its changes, with a serious finding under the line that stops checking the certificate" width="100%">

<br>

- **You see each finding under the line that causes it,** and jump from one to the next.
- **You ask for the fix right there.** The request is written for you, and you send it to the agent.
- **You know whether it was fixed.** After the next turn, it tells you what is solved, what is left and what is new. If a finding is gone only because it was silenced, it does not count as solved.

How strict it is takes one click, for all your projects or for each one, without editing files:

<img src="docs/images/stardust-levels.png" alt="The rules of Stardome in the settings of Stardust, with three levels: Basic, Recommended and Strict" width="100%">

<br>

If you work with agents, [give Stardust a try](https://github.com/termi7805/stardust). It is a first version for Linux, macOS and Windows, and Linux is the one that has been used most. Neither needs the other: Stardome does all of its work from the terminal, and Stardust works without Stardome.

## Try it

You need Git. On Linux, WSL and macOS:

```sh
curl -fsSL https://raw.githubusercontent.com/termi7805/stardome/main/install.sh | sh
```

On Windows, in PowerShell:

```powershell
irm https://raw.githubusercontent.com/termi7805/stardome/main/install.ps1 | iex
```

It downloads a single file from the [releases](https://github.com/termi7805/stardome/releases), checks its SHA-256 and puts it in a folder of yours. The same line updates it. [Other ways, and building it](docs/installing.md).

Then go to a Git project with changes and ask:

```
stardome check --changes
```

It looks at everything since your branch split from the main one, also what is not in a commit yet. If it cannot tell which one is the main branch, give it with `--base <ref>`. `stardome check` reviews the whole project, `stardome explain <rule>` tells you more about a finding, and `stardome --help` has the rest.

## Good to know before you start

- **It is a first version.** Its tests pass on Linux, macOS and Windows, on both processors, but outside Linux x86_64 it has hardly been used ([#2](https://github.com/termi7805/stardome/issues/2)). Settings and formats can change before 1.0.
- **A finding is not a verdict.** Stardome can be wrong, and no findings does not mean that the code is safe.
- **Nothing uses the internet unless you ask for it.** [What can](#what-uses-the-internet).
- **On Windows, it does not start if the repository leads Git to another computer.** It says which setting does it. [More](docs/design.md#network-paths-on-windows).

### What it does not detect
- **Logic failures and badly planned permissions.** It looks for known shapes and does not understand what your program should do.
- **What was already there,** with `--changes`. `stardome check` reviews everything.
- **Intermediate commits.** A secret added and removed in the same branch is not seen, although it is still in the history.
- **Other languages.** Each module reads some of them. `stardome:traps`, for example, knows Rust, TypeScript, JavaScript, Python and Go.
- **What it could not read.** It is listed under "Not reviewed", and the review counts as incomplete, not as clean.

It also reports things that are fine. The page of each module says what it is known to miss, and the design lists the [known limits](docs/design.md#known-limits) of the program. One to know: it reviews repositories that belong to another user of the computer, which Git itself refuses to open.

### What uses the internet
A review does not, unless you turn on one of the last two:

| What | What it sends, and where |
|---|---|
| `stardome download` | Requests for OSV-Scanner and the vulnerability data, to GitHub and Google Storage. They tell the kinds of dependencies (npm, PyPI…), not which ones you have |
| `stardome add` | Requests to GitHub for the module you name or, without a name, for the ones the project asks for |
| `stardome:packages` | The names of the new packages, to the public registries. [What is never sent](docs/modules/packages.md#what-it-never-sends) |
| A module of your own that you approve with network | Whatever it wants, also the code it reviews. [How to limit it](docs/own-modules.md#limiting-its-network) |

There is no telemetry.

## The modules
Each kind of problem has its own module, which can block, warn or be off.

| Module | What it reports | At first |
|---|---|---|
| [`stardome:secrets`](docs/modules/secrets.md) | Passwords and keys written in the files | On |
| [`stardome:traps`](docs/modules/traps.md) | Removed or disabled tests, weaker checks, silenced warnings, swallowed errors | On |
| [`stardome:agents`](docs/modules/agent-settings.md) | Changes in the instructions, permissions, hooks and MCP servers of agents, and hidden text | On |
| [`stardome:defenses`](docs/modules/defenses.md) | Certificates that are not checked, open CORS, removed access checks | On |
| [`stardome:environment`](docs/modules/environment.md) | Risky changes in CI, containers and install scripts | On |
| [`stardome:dependencies`](docs/modules/dependencies.md) | Dependencies with known vulnerabilities, or listed as malicious | Waits for `stardome download` |
| [`stardome:packages`](docs/modules/packages.md) | New packages that do not exist, are very recent or have a misleading name | Off: it asks the public registries |

Each page has its rules, the languages and files it reads, and what it misses.

- **To review dependencies,** run `stardome download` in the project. It says what it downloads and how big it is before it starts.
- **To look up new packages,** run `stardome set stardome:packages block --default`. The registries will see the names of the packages.

## Settings
It works without any. `stardome init` creates a `stardome.toml` to change what blocks and what only warns:

```toml
profile = "recommended"

[modules]
"stardome:traps" = "warn"

[[rules]]
id = "no-http"
text = "http://"
in = "src/**"
message = "Use https for connections"
```

- **Profiles.** `basic` blocks high findings of secrets and agents, `recommended` those of every module, and `strict` medium ones too. Each module can be set to `"block"`, `"warn"` or `"off"`, with [exceptions](docs/settings.md) for a folder or a rule.
- **The settings of the base branch are the ones that count,** so a change cannot relax its own review. [How it works](docs/settings.md#which-settings-are-used).
- **[Your own rules](docs/own-rules.md)** look for a text and show a message, like the one above.
- **[Your own modules](docs/own-modules.md)** are programs in any language. They run isolated, only after you approve them, and only on Linux.
- **[Dismissing a finding](docs/dismissals.md):** `stardome ignore <id> --reason "…"`. It also counts only once it is in the base branch.

## In scripts and other programs
| Exit code | Result |
|---|---|
| 0 | No findings, or findings that do not block |
| 1 | Findings that block |
| 2 | It could not start or write the result |
| 3 | Something could not be reviewed |

`stardome check --format summary` gives a short result in JSON, and `--format sarif` gives SARIF 2.1.0. [How to use it from another program](docs/json.md).

Messages are in English or Spanish, depending on the language of the system. The same change, with the same settings and data, gives the same findings.

## Documentation
| Page | What it has |
|---|---|
| [Usage](docs/usage.md) | Every command, the whole example, what counts as a change, files that Git ignores, exit codes |
| [Settings](docs/settings.md) | Profiles, exceptions, default settings for all your projects |
| [Your own rules](docs/own-rules.md) | How to write and try them |
| [Your own modules](docs/own-modules.md) | How to add, approve and limit them, and [how to write one](docs/writing-a-module.md) |
| [Dismissals](docs/dismissals.md) | When they apply, when they stop counting and what is saved |
| [History and guidelines](docs/history.md) | Remembering which failures repeat, off at first |
| [Using it from another program](docs/json.md) | The JSON of each command |
| [Installing](docs/installing.md) | Each system, step by step, and how to build it |
| [Design](docs/design.md) | How it works inside, and why |

## Development
```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

The [work plan](https://github.com/termi7805/stardome/issues/1) is in the issues.

## License
[MIT](LICENSE). The rules that look for secrets come from [Betterleaks](https://github.com/betterleaks/betterleaks), and a token table from [tiktoken](https://github.com/openai/tiktoken), both also MIT. `stardome licenses` shows those three and the ones of the Rust libraries that go inside the program.
