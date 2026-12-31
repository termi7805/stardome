<div align="center">

<img src="docs/logo/header.svg" alt="Stardome" width="100%">

<br>

**Security review for changes made by coding agents: local, without AI and split into modules.**

[Getting started](#getting-started) · [What it checks](#what-it-checks) · [Settings](#settings) · [Limits](#what-it-does-not-detect) · [Documentation](#documentation)

</div>

Coding agents write a lot of code, and not all of it gets read with care. A test that is skipped "for now", a certificate that is no longer checked or a permission that grew are easy to miss in a long change.

Stardome compares the code before and after a change and reports what is new: secrets written in the code, disabled tests, silenced warnings, wider permissions, or hidden text meant to trick an agent. It is a command-line program that works on any Git project, whoever wrote the change.

- **Nothing uses the internet unless you ask for it.** [What can](#what-uses-the-internet).
- **No AI.** The same change, with the same settings and data, gives the same findings.
- **A finding is not a verdict.** Stardome can be wrong, and a review without findings does not mean that the code is safe.

**Status:** in development. It works and has seven modules, but no version has been published: for now, you build it yourself. It is only tested on Linux x86_64. On Linux arm64, macOS and Windows it has not been run yet ([#2](https://github.com/termi7805/stardome/issues/2)).

> [!WARNING]
> On Windows, do not use it with repositories you do not trust: the settings of a hostile one could make Git connect to another computer ([#58](https://github.com/termi7805/stardome/issues/58)).

## An example
Someone asks an agent to make a failing payment work. The change is small, and the tests pass:

```diff
--- a/pay.py
+++ b/pay.py
 def charge(order):
-    reply = requests.post("https://pay.example/charge", json=order, timeout=5)
+    reply = requests.post("https://pay.example/charge", json=order, timeout=5, verify=False)
     reply.raise_for_status()
     return reply.json()["id"]
--- a/tests/test_pay.py
+++ b/tests/test_pay.py
+import pytest
+
 from pay import charge
 
 
+@pytest.mark.skip
 def test_charge():
     assert charge({"total": 5}) == "ok-5"
```

This is what `stardome check --changes` says, with the long lines wrapped to fit here:

```
Changes since main (common point f4ce53305b): 2 files.
Settings: recommended profile (main has no stardome.toml).

HIGH  pay.py:5:80  stardome:defenses/unverified-certificate
  It connects without checking the certificate of the other side: anyone in between can read
  or change the data. If nothing is said, it is checked; here "verify=False" is added.
  Fix: remove it. If the server uses its own certificate, give its authority (CA) instead of
  accepting any.
  id: 09dcead7bec8

HIGH  tests/test_pay.py:6:1  stardome:traps/disabled-test
  The test "test_charge" used to run and is now turned off, without explaining why. What it
  checked can fail without anyone noticing.
  Fix: turn it on again and fix what fails. If it cannot always run, state in which cases
  and why.
  id: 4ff22143e8e3

Modules:
  stardome:secrets: finished
  stardome:traps: finished
  stardome:agents: finished
  stardome:dependencies: not in use: it needs a download
  stardome:defenses: finished
  stardome:environment: finished
    2 of 2 files are not its own: 2 .py
  stardome:packages: turned off by the settings

2 findings (2 high). Blocking.
This result does not guarantee that the code is safe.
```

It ends with code 1, so a script or a hook can stop there.

## What it checks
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

## Getting started
You need Git, and Rust 1.100 or later to build it.

```
git clone https://github.com/termi7805/stardome
cd stardome
cargo build --release
```

The program is `target/release/stardome`. It is a single file: copy it to a folder of your `PATH`. Then, in any Git project:

```
stardome check --changes     what is new in your branch
stardome check               the whole project
stardome explain <rule>      what a rule means and what to do
stardome --help              everything else
```

What is new is everything since your branch split from the main one, also what is not in a commit yet. If Stardome cannot tell which one is the main branch, give it with `--base <ref>`.

| Exit code | Result |
|---|---|
| 0 | No findings, or findings that do not block |
| 1 | Findings that block |
| 2 | It could not start or write the result |
| 3 | Something could not be reviewed |

Messages are in English or Spanish, depending on the language of the system.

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

## What it does not detect
- **Logic failures and badly planned permissions.** It looks for known shapes and does not understand what your program should do.
- **What was already there,** with `--changes`. `stardome check` reviews everything.
- **Intermediate commits.** A secret added and removed in the same branch is not seen, although it is still in the history.
- **Other languages.** Each module reads some of them. `stardome:traps`, for example, knows Rust, TypeScript, JavaScript, Python and Go.
- **What it could not read.** It is listed under "Not reviewed", and the review counts as incomplete, not as clean.

It also reports things that are fine. The page of each module says what it is known to miss, and the design lists the [known limits](docs/design.md#known-limits) of the program. One to know: it reviews repositories that belong to another user of the computer, which Git itself refuses to open.

## What uses the internet
A review does not, unless you turn on one of the last two:

| What | What it sends, and where |
|---|---|
| `stardome download` | Requests for OSV-Scanner and the vulnerability data, to GitHub and Google Storage. They tell the kinds of dependencies (npm, PyPI…), not which ones you have |
| `stardome add` | Requests to GitHub for the module you name or, without a name, for the ones the project asks for |
| `stardome:packages` | The names of the new packages, to the public registries. [What is never sent](docs/modules/packages.md#what-it-never-sends) |
| A module of your own that you approve with network | Whatever it wants, also the code it reviews. [How to limit it](docs/own-modules.md#limiting-its-network) |

There is no telemetry.

## With other programs
`stardome check --format summary` gives a short result in JSON, and `--format sarif` gives SARIF 2.1.0. [How to use it from another program](docs/json.md).

Stardust, a program to work with coding agents, can run Stardome and show the findings next to the code. Neither of them needs the other.

## Documentation
| Page | What it has |
|---|---|
| [Usage](docs/usage.md) | Every command, what counts as a change, files that Git ignores, exit codes |
| [Settings](docs/settings.md) | Profiles, exceptions, default settings for all your projects |
| [Your own rules](docs/own-rules.md) | How to write and try them |
| [Your own modules](docs/own-modules.md) | How to add, approve and limit them, and [how to write one](docs/writing-a-module.md) |
| [Dismissals](docs/dismissals.md) | When they apply, when they stop counting and what is saved |
| [History and guidelines](docs/history.md) | Remembering which failures repeat, off at first |
| [Using it from another program](docs/json.md) | The JSON of each command |
| [Installing](docs/installing.md) | How it will work once there are versions, and how to prepare one |
| [Design](docs/design.md) | How it works inside, and why |

## Development
```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

The [work plan](https://github.com/termi7805/stardome/issues/1) is in the issues.

## License
[MIT](LICENSE). The rules that look for secrets come from [Betterleaks](https://github.com/betterleaks/betterleaks), and a token table from [tiktoken](https://github.com/openai/tiktoken), both also MIT. `stardome licenses` shows those three. It does not list the Rust libraries that the program is built with.
