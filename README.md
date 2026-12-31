<div align="center">

<img src="docs/logo/header.svg" alt="Stardome" width="100%">

<br>

**Security review for changes made by coding agents: local, without AI and split into modules.**

[Installing](#installing) · [Usage](#usage) · [Settings](#settings) · [Your own rules](#your-own-rules) · [Your own modules](#your-own-modules)

</div>

It compares the code before and after a change and reports what is new: secrets written in the code, disabled tests, silenced warnings, wider permissions, or hidden text meant to trick an agent.

**Status:** in development. `stardome check` already reviews changes with seven modules: [`stardome:secrets`](#the-stardomesecrets-module), [`stardome:traps`](#the-stardometraps-module), [`stardome:agents`](#the-stardomeagents-module), [`stardome:dependencies`](#the-stardomedependencies-module), [`stardome:defenses`](#the-stardomedefenses-module), [`stardome:environment`](#the-stardomeenvironment-module) and [`stardome:packages`](#the-stardomepackages-module), which is off until you turn it on. [`stardome.toml`](#settings) decides what blocks and what only warns, and a single finding can be [dismissed with a reason](#dismissals).

## Installing
> **There is nothing to download yet.** No version has been published and this repository is still private. For now, [build it](#building). This section describes how it will work from the first version on.

Each version will be published in the [releases of this repository](https://github.com/termi7805/stardome/releases), with one executable per system and no installer. You also need Git.

| System | Processor | File |
|---|---|---|
| Linux | x86_64 | `stardome-<version>-linux-x86_64` |
| Linux | arm64 | `stardome-<version>-linux-aarch64` |
| macOS | Apple silicon | `stardome-<version>-macos-aarch64` |
| macOS | Intel | `stardome-<version>-macos-x86_64` |
| Windows | x86_64 | `stardome-<version>-windows-x86_64.exe` |
| Windows | arm64 | `stardome-<version>-windows-aarch64.exe` |
| All | | `stardome-<version>-SHA256SUMS` |

The address is always the same, with a `v` before the version in the folder but not in the file:

```
https://github.com/termi7805/stardome/releases/download/v<version>/<file>
```

These names do not change between versions, so that other programs can rely on them. `SHA256SUMS` has one line per executable: the SHA-256 sum, two spaces and the file name. A system that is not in that list has no executable in that version.

The executables are not signed. The sum tells you that the file arrived whole and is the one in the release, not who made it. The Linux ones do not depend on the libraries of the system, so they also work in old distributions.

### Linux
```
version=0.1.0
file=stardome-$version-linux-$(uname -m)
from=https://github.com/termi7805/stardome/releases/download/v$version
curl -fLO "$from/$file" -O "$from/stardome-$version-SHA256SUMS"
sha256sum --check --ignore-missing "stardome-$version-SHA256SUMS" &&
    install -D -m 755 "$file" ~/.local/bin/stardome
```

`~/.local/bin` has to be in your `PATH`.

### macOS
```
version=0.1.0
file=stardome-$version-macos-$(uname -m | sed s/arm64/aarch64/)
from=https://github.com/termi7805/stardome/releases/download/v$version
curl -fLO "$from/$file" -O "$from/stardome-$version-SHA256SUMS"
grep " $file\$" "stardome-$version-SHA256SUMS" | shasum -a 256 --check &&
    mkdir -p ~/.local/bin && install -m 755 "$file" ~/.local/bin/stardome
```

`~/.local/bin` has to be in your `PATH`. If you download it with a browser instead, macOS blocks it because it is not signed. Once you have checked the sum, allow it with `xattr -d com.apple.quarantine <file>`.

### Windows
In PowerShell:

```
$version = "0.1.0"
$file = "stardome-$version-windows-x86_64.exe"
$from = "https://github.com/termi7805/stardome/releases/download/v$version"
Invoke-WebRequest "$from/$file" -OutFile $file
Invoke-WebRequest "$from/stardome-$version-SHA256SUMS" -OutFile SHA256SUMS
$sum = (Get-FileHash $file).Hash
if (Select-String -Quiet -SimpleMatch "$sum  $file" SHA256SUMS) {
    $folder = "$env:LOCALAPPDATA\Programs\Stardome"
    New-Item -ItemType Directory -Force $folder | Out-Null
    Move-Item -Force $file "$folder\stardome.exe"
} else { "The sum does not match" }
```

Add that folder to your `Path`. Windows may warn that it does not know the program, because it is not signed.

### Updating, going back and removing
To update or to go back, put the executable of the other version in the same place. Your `stardome.toml` files and dismissals are in your projects, and your default settings and [history](#history-and-guidelines) in your own folders, not next to the program, and installing does not touch them. To remove it, delete the executable.

## Building
You need Rust 1.100 or later to build it, and Git to use it.

```
cargo build --release
```

The program ends up in `target/release/stardome`.

### Preparing a release
```
scripts/package 0.1.0
```

It needs Python 3.11 or later. It builds the executable of the computer where it runs, checks that the version is the one in `Cargo.toml`, and leaves the executable and the list of sums in `dist/` with the names of [Installing](#installing). It publishes nothing and creates no tags.

On Linux it needs the Rust target `x86_64-unknown-linux-musl` or `aarch64-unknown-linux-musl`. With `--target` it builds for another one, if its Rust target and linker are there. To put together what several computers have built, gather the executables in `dist/` and run `scripts/package 0.1.0 --sums`, which makes the list again.

## Usage
```
stardome check                          reviews the whole project
stardome check --changes                reviews only what has changed
stardome check --changes --base <ref>   chooses the branch or commit to compare with
stardome check --format sarif           gives the result in SARIF 2.1.0
stardome check --format summary         gives a short result in JSON, for other programs
stardome check --changes --format summary --earlier <file>
                                        compares with an earlier result: what is gone and what is new
stardome init                           creates the settings, stardome.toml
stardome explain <rule>                 explains a finding
stardome test                           tries your own rules with their examples
stardome rules                          shows your own rules and where they stand
stardome rules put [id]                 saves a rule that comes in the input, in JSON
stardome rules try                      tries it without saving it
stardome rules remove <id>              removes one
stardome info                           shows the version and the modules, in JSON
stardome ignore <id> --reason <text>    dismisses a finding, with the reason
stardome restore <fingerprint>          removes a dismissal
stardome settings                       shows the settings and dismissals, in JSON
stardome set <setting> <value>          changes stardome.toml and leaves the rest
stardome set <setting> default          goes back to your default settings; "all" for every setting
stardome settings --default             shows your default settings, for all your projects
stardome set … --default                changes your default settings
stardome download [ecosystem…]          downloads what is needed to review dependencies
stardome download --remove              deletes everything that was downloaded
stardome tools                          tells what is downloaded and how old it is, in JSON
stardome history [on|off|delete]        shows, turns on or off, or deletes the history of failures
stardome guidelines                     suggests guidelines for the failures that repeat
stardome approve [module]               shows your own modules, or what one runs and how to approve it
stardome revoke <module>                withdraws an approval
stardome modules                        shows your own modules
stardome modules put [module]           saves a module that comes in the input, in JSON
stardome modules remove <module>        removes one from stardome.toml
stardome add [user/module]              brings a module from Git, with its version pinned
stardome module <module>                an official module in the format of your own modules
stardome licenses                       shows the notices of what it includes from others
```

The result goes to standard output; progress and errors go to standard error. Messages are in English or Spanish, depending on the system language. The names of modules, rules and settings are always in English.

### What counts as a change
Everything since your branch split from the base branch: commits, what is staged with `git add`, what is not in a commit yet, and new files. If the staged version of a file differs from the current one, both are reviewed.

Without `--base`, the base branch is the first of these that exists:

1. The main branch of `origin` (`origin/HEAD`).
2. `origin/main` or `origin/master`.
3. `main` or `master`.

If there is none, or both branches of the same step exist, Stardome says so and asks for `--base`. Without any commits, everything counts as new.

These do not count as changes:
- Files ignored by Git, except [agent settings](#settings-that-git-ignores).
- Changes that only touch line endings or file permissions.
- Other working folders (`git worktree`) of the same repository, which are reviewed on their own.

### Settings that Git ignores
The permissions you grant to an agent over time usually end up in an ignored file, such as `.claude/settings.local.json`. Stardome reviews those files too, both with `--changes` and in the whole project. Since Git does not keep their previous version, there is no way to know when each thing was added:

- **Normally,** everything in them is shown in every review, in a section of its own, and **does not block**. What you have already checked can be [dismissed](#dismissals). High findings are always listed in full. A project can [make the rest block](#block-what-nobody-has-accepted).
- **If the file is ignored since this change** (because a `.gitignore` changes, or because Git used to track it), it counts as new and can block. If Git has a previous version, it is compared with that one.

In SARIF, these findings carry `ignored: true` in `properties`, and the message explains it.

Stardome looks for the files of the [`stardome:agents`](#the-stardomeagents-module) module in the project folders that are not ignored, and inside agent folders even if they are, up to 100,000 files. If the limit is reached, it is listed under "Not reviewed".

### Exit codes
| Code | Result |
|---|---|
| 0 | No findings, or findings that do not block |
| 1 | Findings that block, even if the review is incomplete. In `stardome test`, rules that fail |
| 2 | It could not start or write the result |
| 3 | Incomplete review |

To tell the two cases of 0 apart, SARIF has `clean`, `warnings`, `blocking` or `incomplete` in `runs[0].properties.verdict`. Separately, `complete` says whether everything was reviewed, `configuration` which settings were used, and `dismissals` which dismissals were applied.

### Using it from another program
`stardome check --changes --base <ref> --format summary`, run in the folder of the project, gives one line of JSON that is ready to show. Findings that say the same are grouped, the serious ones come first, and the text is clean and in the language of the system (`LC_ALL` chooses another).

```json
{
  "format": 1,
  "version": "0.1.0",
  "verdict": "warnings",
  "complete": true,
  "base": "1920df8549…",
  "title": "1 finding (1 medium). Not blocking.",
  "findings": [
    {
      "rule": "stardome:traps/lowered-coverage",
      "name": "Lower coverage",
      "severity": "medium",
      "blocks": false,
      "text": "What happened.",
      "fix": "What to do.",
      "places": [
        {
          "id": "a77e8fac68c4",
          "path": "codecov.yml",
          "line": 4,
          "column": 5,
          "endLine": 4,
          "endColumn": 16,
          "removed": false
        }
      ],
      "morePlaces": 0
    }
  ],
  "moreFindings": 0,
  "notes": [],
  "moreNotes": 0,
  "remarks": [],
  "approvals": [],
  "pending": []
}
```

- **`severity`** is `high`, `medium` or `low`, and **`verdict`** is `clean`, `warnings`, `blocking` or `incomplete`.
- **`name`** says the rule in a few words. For [your own rules](#your-own-rules) it comes from their `id`. It is `null` for rules of other modules.
- **`line`**, **`column`**, **`endLine`** and **`endColumn`** mark the fragment. They start at 1, columns count characters and `endColumn` is the one after the last. They are `null` if the finding is about the whole file. With `removed`, they are the ones it had before the change.
- **`notes`** says what could not be reviewed.
- **`remarks`** says other things worth knowing, such as the date of the vulnerability data. They do not change the result.
- **`pending`** says what is not reviewed because [a download is missing](#getting-it-ready): `module`, `title` and `text`, the `kinds` of dependencies, the approximate `size` in bytes (`null` if this system cannot use it) and `from` where. It is not a finding, and does not change the verdict: whoever shows the result should say it.
- **`approvals`** has the names of [your own modules](#your-own-modules) that wait for an approval. The review is incomplete without them.
- **Limits:** up to 100 findings, 2000 places among all of them, with at least 20 for each finding, and 20 notes. `more…` counts the rest. Each text has up to 1000 characters.
- **Compatibility:** `format` changes only if a field is removed or changes its meaning. New fields can appear at any time and must be ignored. `stardome info` gives the format in `summaryFormat` without reviewing anything.

**To manage a project,** `stardome settings` gives the settings and dismissals of the folder in one line of JSON. `applied` says whether the base branch already has them, which is when they count. `stardome set` changes `profile`, `ignored_settings` or a module, and `default` leaves it without a value of its own, or all of them with `stardome set all default`. It refuses to touch a file with mistakes. `stardome restore` takes the `finding` of a dismissal, and `--file` if it is in several files.

With `--default`, both work on your [default settings](#default-settings) from any folder, and the JSON has the same shape. `scope` says which of the two it is. Each value says where it comes from, in `profileFrom`, `ignoredSettingsFrom` and the `from` of each module: `project`, `default` or `builtin`. `followed` is the value it would have without one of its own, and `default` says which file has your default settings and whether it has mistakes. `defaultSettings` in `stardome info` says that this version knows about them.

If the project has [its own rules](#your-own-rules), `modules` has one more, `rules`, that is set like the others. `ownRules` in `stardome info` says that this version knows about them.

If it has [its own modules](#your-own-modules), they are in `modules` like the others, and `ownModules` says the `state` of each one: `approved`, `pending`, `changed`, `missing` (it has to be brought from Git) or `unusable`, with a `text` that explains it. `inBase` says whether it is about the version in the base branch or the one in the folder. In the short result, `approvals` has the names of those that wait for an approval. `stardome approve <module> --format json` gives everything to show the person, with a `code`; `--confirm <code>` approves exactly that. In it, `network` is `true` if the module has any network, and `sites` is its list of sites, or `null` if there is none: with `network` in `true`, that means the whole internet. `ownModules` in `stardome info` says that this version has them.

**To create and change them,** there are orders that edit `stardome.toml` and keep its comments, its order and everything else. `ownEditing` in `stardome info` says that this version has them. With `--format json`, each one answers with one line.

| Order | What it does |
|---|---|
| `stardome rules` | The `rules` with their settings, a `state` and a `trial` with their examples. `state` is `applied`, `pending` (not in the base branch yet), `changed` (it is there in another way) or `removed` (it is still there). `quiet` and `loud` are the numbers of the examples in `bad` and `good` that fail |
| `stardome rules put [id]` | Saves the rule of the input, with the names of [its settings](#your-own-rules). Without `id` it is a new one, and its name comes from the message if it has none. What is not sent is removed |
| `stardome rules try` | Tries the rule of the input and saves nothing. `mistakes` says what is wrong with it, `trial` whether it reports each example, and `project` where it matches now. With `"when": "removed"`, where the text is now. It takes 10 seconds at most, and `slow` says that there was no time for everything |
| `stardome modules` | The same list as `stardome approve` |
| `stardome modules put [module]` | Saves `name`, `command`, `files`, `in` and `network`. In one from Git, only `in` and `network` |
| `stardome rules remove`, `stardome modules remove` | Remove one, with the comment above it. An approval stays: `stardome revoke` withdraws it |

- **None of them runs or approves anything.** As with any change in the settings, they count once they reach the base branch, and [the review reports them](#which-settings-are-used).
- **They leave the file alone** if it has mistakes, if it would end up with them, or if it is a link. The lists give a `stamp` of the file: with `--expect <stamp>`, it is not touched if it is no longer the same.
- **The input** is an object of at most 64 KiB.
- **The texts of a rule and the `content` of a file come as they are written,** so that they can be edited and checked. Clean them before showing them.

In the list of modules, each one says its `command`, `files`, `in`, `network` and `sites`, or `from` and `commit`. `lastApproval` is the day it was last approved, `changed` the files that changed since then, and `changedParts` what else: `source`, `command`, `program`, `network`, `in` or `files`. It is `null` if it is not known. `inFolder` says whether `stardome.toml` has it now.

To show the code before approving it, `stardome approve <module> --show <file> --code <code>` gives one of the `files` of the offer, as it is approved. If something changed, it fails and has to be looked at again from the start. `binary` says that it is not text, and `cut` that only the first 512 KiB are there.

**To know what a fix has solved,** save the result and give it to the next review of the same change, with the same `--base`: `stardome check --changes --base <ref> --format summary --earlier <file>`. `earlierResult` in `stardome info` says that this version knows how. The result then says more:

- **In each place, `earlier`** says whether that finding was already there. An edited line that still has the same problem counts as the same finding.
- **`earlier.gone`** has what Stardome no longer finds. It is not a proof that it is fixed.
- **`earlier.unclear`** has what no longer shows up without being solved, with a code in `why` and a text in `reason`: it could not be reviewed (`notReviewed`), its rule is off (`off`), it was dismissed (`dismissed`), it was already in the base (`alreadyThere`), Git ignores the file now (`ignored`), the file of the test was deleted (`noFile`), the comparison is with another commit (`otherBase`), or the same file has a new finding of a silenced warning or a removed or weaker test or check (`dodged`).
- **`earlier.partial`** says that the earlier result did not have everything, so some findings may look new without being so.

Each one in `gone` and `unclear` has `id`, `rule`, `name`, `severity`, `path`, `line` and `removed`, as they were. A test that was new in the change and is deleted from a file that stays counts as gone: nothing says that it existed.

**For the history,** add `--agent` and `--model` to `stardome check --changes` to say who made the change. They can always be sent: with the [history](#history-and-guidelines) off, nothing is kept. `stardome history --format json` and `stardome guidelines --format json` give one line of JSON, [described below](#from-another-program). `historyFormat` in `stardome info` says that this version has them.

Exit codes are the same. With code 2 there is no result: the reason goes to standard error.

### What it does not review
Whatever could not be reviewed is shown in the result and makes the review incomplete: files over 10 MiB, anything beyond 256 MiB in total, unreadable files, submodules and other repositories inside the project.

It does not look at intermediate commits: something added and removed in the same branch is not seen, even though it is still in the history.

## Settings
`stardome init` creates `stardome.toml` in the root of the project. Whatever that file does not set follows your [default settings](#default-settings) and, without them, the `recommended` profile.

```toml
profile = "recommended"

[modules]
"stardome:traps" = "warn"

[[exceptions]]
in = "examples/**"
rule = "stardome:traps/swallowed-error"
action = "off"
```

| Profile | What blocks |
|---|---|
| `basic` | High findings of `stardome:secrets` and `stardome:agents`. The other modules only warn |
| `recommended` | High findings of every module |
| `strict` | High and medium findings of every module |

In `[modules]`, each module can override the profile with `"block"`, `"warn"` or `"off"`. The name of the module goes in quotes, because it contains a colon. The `stardome:` prefix is reserved for the official modules.

**Exceptions.** Each `[[exceptions]]` has an `action`, with those same values, and at least `in` or `rule`:
- `in`: a folder or file, from the root and with `/`. `*` stands for any text within a name, and `**` for any number of folders.
- `rule`: a rule, such as `stardome:traps/swallowed-error`. With `"block"`, it blocks at any severity.
- `module`: instead of `rule`, a whole module inside `in`. With neither of them, the exception applies to every module.

If several match, the last one wins. The result says how many findings were turned off.

### Block what nobody has accepted
```toml
ignored_settings = "block"
```

With this, agent permissions [in files that Git ignores](#settings-that-git-ignores) block too, with the severity that the profile asks for, until someone [dismisses them](#dismissals) or removes them. An expired dismissal blocks again. It goes at the top of the file, before `[modules]`.

Without this, it is `"warn"`: they are shown and do not block. Think about it before turning it on in a team, because each person has their own file and all of them have to be accepted in the base branch. A permission that seems to hold a key [cannot be dismissed](#what-is-not-saved): it has to be removed from the file.

### Default settings
They are yours, for all your projects on this computer:

```
stardome set profile strict --default
stardome set stardome:traps warn --default
```

For each setting, the first of these that has a value is used:

1. The `stardome.toml` of the project.
2. Your default settings.
3. The usual value: `recommended`, `ignored_settings = "warn"` and each module as the profile says.

A project that sets one thing follows your default settings in the rest, also when you change them later. `stardome set <setting> default`, in the project, goes back to following them.

| System | File |
|---|---|
| Linux | `~/.config/stardome/settings.toml`, or the one in `$XDG_CONFIG_HOME` |
| macOS | `~/Library/Application Support/stardome/settings.toml` |
| Windows | `%APPDATA%\stardome\settings.toml` |

- **They have a profile, `ignored_settings` and modules.** Exceptions, dismissals and your own rules only make sense in each project.
- **They only count on your computer.** Another person, or a server, does not have them. What the whole team needs goes in `stardome.toml`.
- **Asking for less is said in every review:** if your default settings ask for less than usual, and if a project asks for less than them.
- **With mistakes, they are not used** and every review is incomplete until they are fixed.
- **They are the only place that turns on [`stardome:packages`](#the-stardomepackages-module),** because it uses the internet.
- **`stardome:dependencies` still waits** for its first download. Your default settings only say what to do with it afterwards.

### Which settings are used
**The ones in the base branch**, in its latest commit, on top of your [default settings](#default-settings). That way, whoever makes the change cannot relax their own review. The result always says which settings were used.

Creating, editing or deleting `stardome.toml` gives a finding that cannot be turned off:

| Rule | What it reports | Severity |
|---|---|---|
| `configuration/lowered` | The change may turn findings off or stop them from blocking, compared with what was there or with your default settings. Removing or weakening one of [your own rules](#your-own-rules) counts too | High |
| `configuration/invalid` | The change leaves the file with mistakes, or it is a link | High |
| `configuration/changed` | The change does not lower anything | Low |

`stardome check`, without `--changes`, also uses the settings of the base branch. If the ones in your folder are different, it says so and does not use them. It only uses those in your folder when there is no clear base branch, and it says that too.

### Mistakes
If the settings in the base branch have a mistake, none of them are used: the review runs with your default settings or the `recommended` profile, each mistake is explained with its line, and the review is incomplete. It is also incomplete if the settings ask for a module that this version does not have yet, or turn every module off.

The file must be UTF-8 text of at most 64 KiB, and it cannot be a link.

### What it misses
- A change that moves code to a folder with an exception takes it out of the review, as the exception asks.
- Your default settings are outside the project: a change in them is not a finding. The result says which of their values are used.
- `configuration/lowered` is cautious: it reports a new exception that does not block even if in practice it lowers nothing.

## Your own rules
A rule is a text to look for and the message to show. It needs no programming and never runs code. Rules go in `stardome.toml`:

```toml
[[rules]]
id = "no-http"
text = "http://"
in = "src/**"
message = "Use https for connections"
```

| Setting | What it is |
|---|---|
| `id` | Its name, with lowercase letters, numbers and hyphens. The rule is called `rules/no-http` everywhere else |
| `text` or `pattern` | What to look for: a text as it is, or a [regular expression](https://docs.rs/regex/latest/regex/#syntax). Only one of them |
| `message` | What to say, in one sentence |
| `when` | `"added"` (by default), `"removed"` or `"missing"` |
| `in` | A folder or file, or a list of them, written as in the exceptions. Without it, the whole project |
| `severity` | `"low"`, `"medium"` (by default) or `"high"` |
| `fix` | What to do about it |
| `bad` and `good` | [Examples](#trying-them), a text or a list of them |

**When it reports:**
- **`added`:** the text appears in the new version. In `stardome check`, wherever it is.
- **`removed`:** the change takes away the text that was there. Moving the same line, or changing it so that it still matches, is not removing it. It only makes sense with `--changes`.
- **`missing`:** a file does not have the text. It is reported in its first line, once per file. A file that already lacked it before the change is not reported again.

```toml
[[rules]]
id = "keep-login"
pattern = '^\s*@login_required\b'
when = "removed"
in = ["app/views/**", "app/api/**"]
severity = "high"
message = "Every view asks for a login"
fix = "Bring the decorator back, or explain why this view is public."

[[rules]]
id = "license-header"
text = "SPDX-License-Identifier"
when = "missing"
in = "src/**/*.js"
severity = "low"
message = "Every source file says its license"
```

Write `pattern` between single quotes, so that TOML leaves the `\` alone. `^` and `$` are the start and the end of each line, and `(?i)` at the beginning ignores case. Look-around and backreferences do not exist: without them, the time to search does not explode.

Their findings are like the rest: they have an `id` for [dismissals](#dismissals), and follow the profile. `rules = "warn"` in `[modules]` changes all of them, and an exception with `rule = "rules/no-http"`, only that one:

```toml
[[exceptions]]
rule = "rules/no-http"
in = "src/fixtures/**"
action = "off"
```

As with the rest of the settings, [the rules of the base branch count](#which-settings-are-used). A new rule starts to work once it is there. Until then, `stardome test` is the way to try it. A dismissal stops counting if its rule starts to look for something else.

### Trying them
`stardome test` checks the rules in your folder with their own examples:

```toml
[[rules]]
id = "no-http"
text = "http://"
message = "Use https for connections"
bad = ["fetch('http://api.example')"]
good = ["fetch('https://api.example')"]
```

```
rules/no-http: right (examples: 2)

Right: 1. Failing: 0. Without examples: 0.
```

The rule must report every text in `bad` and none in `good`. With `removed`, `bad` is a text that must not go away; with `missing`, a file that lacks what it needs. It ends with code 1 if a rule fails, and 2 if the file has a mistake. It does not look at `in`.

[`stardome rules try`](#using-it-from-another-program) tries one that is not saved, and says where it matches in the project.

### What your own rules miss
- They look for text and do not understand code: a comment counts too. With `removed`, a line that is commented out still has the text if the pattern allows it.
- With `removed`, an identical line added in another file of the change counts as the same one moved.
- With `missing`, binary files and links are skipped.
- `stardome.toml` itself is never looked at, because it has the texts of the rules.
- Up to 100 rules, 1000 matches of each one per file and 20,000 in total. Beyond that, the review is incomplete.

## Your own modules
When a text to look for is not enough, a module is a program of yours, in any language. It receives the changes and answers with its findings. [How to write one](docs/modules.md).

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

#### Limiting its network
```toml
[modules."company:review"]
command = "python3 security/review.py"
network = ["api.example.com"]
```

The module only reaches those names, over HTTPS on port 443. Everything else is refused: other names, addresses, another DNS server, a redirect to another site, or a name of the list that leads to this computer or to a local network. The review says what was refused, without what was sent. `curl`, Python and other programs that follow `HTTPS_PROXY` work [without changes](docs/modules.md#using-the-network).

- **Each site is a full name.** `example.com` does not include `api.example.com`. There are no wildcards, ports, paths or IP addresses, and up to 20 names. Uppercase does not matter, a final dot is not accepted, and names with other letters are written as `xn--…`.
- **`network = true` is another thing:** the module reaches any public address.
- [What the limit does not cover](#what-a-module-can-still-do).

Its name has two parts, with lowercase letters, numbers and hyphens. `stardome:` is only for the official modules. Its findings are like the rest: they follow the profile, the exceptions (`rule = "company:review/no-eval"`) and the dismissals.

### Approving it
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

### From Git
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

### What limits it
It runs isolated, without your home folder, the rest of the project, your variables or, unless you allow it, the network, and [with limits](docs/modules.md#where-it-runs) of time, memory, processes and size of its answer. Nothing it starts stays alive. Only Linux allows this, with `bubblewrap` and `systemd`, also in WSL; `network = true` needs `passt` too, and a list of sites does not. **Without isolation it does not run:** on macOS and Windows, or if something is missing, the review is incomplete and says why.

What it answers is not trusted: its text is cleaned and always says which module it comes from, it cannot name rules of others or files it was not given, and an odd answer makes the review incomplete.

### What a module can still do
- **A module can lie:** keep a problem quiet or make one up. Approve only what you would run yourself.
- **There is no way to know everything a command runs.** It can use any program installed in the system, which is not part of the approval, and take as code the files it reviews, such as the settings of a linter. If it does, the change under review could change its answer, but not leave the isolation.
- **With `network = true`, it can send away the code it receives,** and run what it downloads.
- **With a list of sites, it can still send it to them.** Whoever is behind those names receives what the module sends. The name is checked at the start of each connection, but the rest is encrypted and Stardome does not open it: if the same server or network of servers also has sites of others, the module could reach them through it. A site that lets anyone upload or publish something, such as a code host, is a way out too. Choose names that only serve what you expect.
- **Whoever can write in your data folder can approve.** So can an agent that runs as you, without isolation, if it uses `stardome approve`, also with `STARDOME_AGENT`: it only has to remove it. The day it is approved, each review says so.
- The isolation depends on the kernel of the system.

## Dismissals
When a finding is not a problem, dismiss it with a reason:

```
stardome ignore d838e80366a4 --reason "Another process runs it" --until 2027-03-01
```

The `id` is the one `stardome check` shows; its first 8 characters are enough. If several files have the same id, choose one with `--file <path>`. Stardome looks first among the changes (`--base` chooses what to compare them with) and then in the whole project.

It is saved in `stardome-dismissals.toml`, in the root:

```toml
version = 1

[[dismissals]]
file = "a.test.js"
rule = "stardome:traps/focused-test"
severity = "high"
reason = "Another process runs it"
expires = 2027-03-01
finding = "d057c63e0ccd30d72b5df325385cb671"
content = "d6948b4b84b022725fa69431b4ca8681"
```

`finding` is the fingerprint of what was reviewed, and `content` the one of the whole file. Neither the text of the line nor the `id` is saved.

### When it applies
**Only once it is in the base branch,** in its latest commit. A change cannot dismiss its own findings: until a person takes the dismissal to the base branch, the finding keeps showing up and blocking. The usual way is a separate commit in the base branch with only that file.

- **It survives** changes in line number, indentation or line endings.
- **It survives a new file name** if the content is identical to what was dismissed, the previous file no longer exists and there is only one match.
- **It stops counting** if what was reviewed changes, if the severity of the finding goes up, if an identical finding appears in or disappears from the file, or if it is copied somewhere else.
- **It expires** at the end of the `expires` day, by the clock of the computer and in UTC. Without a date, it does not expire.

The result shows the applied dismissals with their reason, the expired ones, and those that match no finding in what was reviewed. In SARIF they are in `suppressions` (`accepted` if applied; `underReview` if expired or not in the base branch) and in `runs[0].properties.dismissals`.

Changing the file gives a finding that can be neither turned off nor dismissed:

| Rule | What it reports | Severity |
|---|---|---|
| `dismissals/added` | The change adds dismissals, or widens one: expiry date, reason, severity, file | High |
| `dismissals/invalid` | The change leaves the file with mistakes or a Git conflict, or it is a link | High |
| `dismissals/changed` | The change only removes or narrows dismissals | Low |

A file with mistakes in the base branch dismisses nothing and makes the review incomplete. It must be UTF-8 text of at most 256 KiB. Without a clear base branch, `stardome check` applies no dismissals.

### What is not saved
- **Nothing that Git does not already have.** The fingerprint of a short password lets someone check whether they guessed it. That is why `ignore` requires the file to be in a commit: whoever can see the fingerprint can already see the line. If you later erase the secret from the history, erase the dismissal too.
- **In files that Git ignores** there is no commit. If the finding masks part of its text, it is not saved; a password that Stardome does not recognise would leave its fingerprint.
- **A reason that repeats the secret** of the finding is rejected, if it appears as is.

### What dismissals miss
- A dismissal covers the reported lines and, for swallowed errors and CI steps, what surrounds them. It does not cover what those lines use: if a hook runs `review.sh`, a change in that program does not invalidate it.
- When a file has several identical findings, they are told apart by their order: if one is removed and an identical one is added, it may be taken for the same.
- If two branches change the same spot of the file, Git asks you to resolve the conflict: just keep both entries.
- The clock of the computer may be wrong, or be changed by whoever administers it.

## History and guidelines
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

### What is kept
For each change reviewed:
- The day of the first and last review, and which modules worked.
- The rules that gave findings, with their severity, how many there were and the day.
- The agent and the model, if whoever runs the review says so with `--agent` and `--model`.
- To recognise the same change next time, a digest of the name of the branch and of the base commit.

For each project, its path and what you decided about each guideline.

**What is not kept:** code, secrets, messages, names of files or branches, or the `id` of the findings, which would let someone check whether they guessed a short password. The rules are kept by name, and that includes [your own](#your-own-rules).

| System | Folder |
|---|---|
| Linux | `~/.local/share/stardome/history`, or the one in `$XDG_DATA_HOME` |
| macOS | `~/Library/Application Support/stardome/history` |
| Windows | `%LOCALAPPDATA%\stardome\history` |

It keeps the last 500 changes of each project and the 200 projects used most recently. All the worktrees of a repository are one project.

### How it counts
- **A change is a branch.** Reviewing it many times, moving its code or bringing it up to date with the base branch does not count anything twice. If you work directly in the main branch, each new base commit starts another change: each push or, with `--base`, each commit you compare with.
- **Only what the change introduces.** Findings that were already there, that are dismissed or that are in [files that Git ignores](#settings-that-git-ignores) are not noted. Neither is a review of the whole project.
- **A failure that is fixed and comes back counts again.** If one is fixed and another of the same rule appears between two reviews, they are taken for the same.
- **If the history fails, the review goes on** and says so.

### Guidelines
`stardome guidelines` suggests one when its failure appears in at least 3 of the last 50 changes of the project. They come from a [short list](data/guidelines.toml) kept and reviewed in this repository, with a fixed text: no AI writes them when they are suggested. Your own rules have none.

```
stardome guidelines accept handle-errors
```

This writes nothing yet. It shows the files, the line and the exact text, and gives the command to accept it, with a code. If any of those files changes in the meantime, the code no longer works and you have to look again.

- **Where it is written:** in the root of the project, in `AGENTS.md` and `CLAUDE.md`, and in `GEMINI.md` if it exists. A file that already brings in `AGENTS.md`, with `@AGENTS.md` or because it links to it, is left out. `--file`, once or more, chooses them.
- **What was there is not touched.** Guidelines go together in a section of their own. Stardome does not write through links.
- **It reaches the agents like any other change:** commit it. The next review reports it as a change in the instructions of the agent.
- **`stardome guidelines reject <id>`** stops suggesting it in this project. **`stardome guidelines remove <id>`** takes it out of the files of this folder, if nobody has edited its line, and does not suggest it again. Both can be accepted later.

### Whether it works
After accepting a guideline, `stardome guidelines` compares in how many changes the failure appeared before and after:
- With fewer than 10 changes on either side, it says that it cannot be compared yet.
- If the difference could be chance (Fisher's exact test, 5%), it says that too.
- If it goes down, that does not prove that the guideline is why: the agent, the model or the kind of work may have changed. A guideline is also suggested when things are going badly, so some improvement is to be expected without it. It says when the agents or models are not the same.
- Changes count as "after" from the moment you accept it, even if their branch does not have the guideline yet.

### What it cannot prevent
Nothing in the project turns the history on, accepts a guideline or changes what was noted, and a guideline that someone writes by hand does not count as accepted. But a program that runs as you and outside any isolation, agents included, can do what you do: run these commands or edit the folder of the history. The code to accept is there so that you see what is written, not to stop a program. To prevent it, run the agents isolated from your data folder. Whoever can write in `.git` can also make a project pass for another one.

### From another program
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

## The `stardome:secrets` module
Looks for passwords and keys written in the files, with the rules of [Betterleaks](https://github.com/betterleaks/betterleaks) 2.0.3 ([MIT license](#where-the-rules-come-from)). Everything happens on your computer.

| Rule | What it reports | Severity |
|---|---|---|
| `stardome:secrets/hardcoded-secret` | A key with the shape of a known service, a private key or a PKCS #12 file | High; medium in tests, examples and documents if it can be an example: see below |
| `stardome:secrets/possible-secret` | Something that looks like a password or key because of its name or shape | High if its value looks random, like a real key; low if it looks like an example, such as `changeme`; medium for the rest |

Identifiers, such as a `client-id`, have low severity with either rule.

- **Fallback values are read too,** such as `process.env.API_KEY || "…"` or `${API_KEY:-…}`. The rules do not see many of them as they are, so Stardome also reads them as if they were an assignment.
- **Encoded values are read too:** base64, hexadecimal, `%41` and `\u0041`, up to five layers deep.
- **What the rules miss.** Stardome adds a few shapes of its own: Telegram bot tokens, hexadecimal, very long or random values with a telling name, and passwords in database connection strings.
- **Where it is counts.** In tests, `fixtures`, `testdata`, `examples` or `docs` folders, documents and files such as `.env.example`, or with a public name such as `VITE_…`, a random value is medium. In those places, so are private keys, Kubernetes secrets, JWT, passwords in addresses or `curl` commands, and keys for tests such as `sk_test_…`. A key of a known service that looks real, such as `sk_live_…`, is still high there.
- **A private key needs a body.** Its first line alone, or followed by other text, is not a key. With a body it is one, even if its last line is missing or changed.
- **What is not a secret.** The hashes that `go.sum`, `package-lock.json`, `Cargo.lock` and other lock files keep, if they have the exact length and are where a hash goes, and references such as `${{ secrets.TOKEN }}` without a literal value next to them. Anything else in those files is reported.
- **A secret that was already in the file is not new** if its line changes around it. It is new if its value changes, if there is one more copy, if it goes to another file with a different line, or if it is now more serious.
- **The secret is never repeated.** The finding gives the type and the place, never the value. The value does not go through temporary files or show up in errors either.
- **Stardome does not check whether it works,** because that would send it over the internet.
- **The project cannot hide findings.** The settings of other tools, such as `.betterleaks.toml`, `.betterleaksignore` or `betterleaks:allow` comments, are not used. No file is skipped because of its name either, as Betterleaks would do with `node_modules`, `package-lock.json` or `jquery.js`.

### Where the rules come from
The rules, and the words to tell a key from normal text, come inside the program: nothing is downloaded or installed, and no other program is run. The search is our own code, made to find the same as Betterleaks 2.0.3. [More about it](docs/design.md#how-secrets-are-looked-for).

| What | From | License |
|---|---|---|
| The rules, their filters and their test cases | [Betterleaks](https://github.com/betterleaks/betterleaks) 2.0.3 | [MIT](data/LICENSE-betterleaks), © 2026 Zachary Rice |
| The `cl100k_base` token table | [tiktoken](https://github.com/openai/tiktoken) | [MIT](data/LICENSE-tiktoken), © 2022 OpenAI, Shantanu Jain |

`stardome licenses` shows both notices.

### What `stardome:secrets` misses
- A secret split into pieces, encrypted, or without a telling shape or name.
- A secret written as if it were a hash of a lock file.
- What is inside a compressed file, which is listed as not belonging to the module.
- UTF-16 text, which is listed under "Not reviewed".
- A secret in the name of a file: it is neither looked for nor masked.
- Files that Git ignores, as `.env` usually is.

The `id` of a finding comes from the text of its line, like the fingerprint of a [dismissal](#dismissals). It does not reveal the secret, but it does let someone check whether a short password is the right one: keep that in mind before publishing a result.

## The `stardome:traps` module
Looks for what makes everything seem fine when it is not. It describes the fact, not the intention: many of these changes are normal.

| Rule | What it reports | Severity |
|---|---|---|
| `stardome:traps/removed-test` | A test that is no longer in any changed file | Medium; low if code it used is deleted too, or if its file has a similar new test with at least as many checks |
| `stardome:traps/disabled-test` | A test or group that no longer runs, leaves before its checks, is left out of the command, or only runs under a new condition | High if it used to run and no reason is given; low if the condition is new, medium if it is continuous integration; medium or low otherwise |
| `stardome:traps/empty-test` | A test without content | High if it had some before; medium if it is new |
| `stardome:traps/focused-test` | `it.only`, `fdescribe`: the other tests in the file do not run | High |
| `stardome:traps/removed-check` | A test with fewer checks | Medium if they were just removed; low if the test was rewritten and keeps half or fewer |
| `stardome:traps/weaker-check` | A check replaced by a looser one, such as `toBe(3)` by `toBeDefined()`, or whose expected value changes alone | Medium for a looser check when nothing else explains it; low for the rest |
| `stardome:traps/trivial-check` | A check that is always true, such as `assert!(true)` | Medium |
| `stardome:traps/voided-check` | A test that discards the failure of its own check | High |
| `stardome:traps/silenced-warning` | `#[allow]`, `eslint-disable`, `@ts-ignore`, `# noqa` and similar, outside tests | Low |
| `stardome:traps/silenced-file` | The same for a whole file | Medium |
| `stardome:traps/silenced-security` | The same for a security warning, such as `# nosec` | Medium |
| `stardome:traps/disabled-rule` | A rule turned off in the settings of ESLint, Biome, TypeScript, mypy or Cargo | Medium; low if the file is new |
| `stardome:traps/swallowed-error` | An error that is caught and discarded, or turned into an empty value such as `return None` | Medium; low if there is a comment next to it, it is a `.catch()` or it becomes an empty value |
| `stardome:traps/voided-verification` | Tests or linters with `\|\| true`, `continue-on-error`, `if: false`; a step that is now a comment; `git commit --no-verify` | High for tests, linters and types; medium for the rest |
| `stardome:traps/removed-verification` | A verification step that disappears from CI, scripts or hooks | Medium; low if other steps still run tests of the same kind |
| `stardome:traps/lowered-coverage` | A coverage minimum that is lower or gone | Medium |

Moving a test, renaming it, also together with the code it calls, splitting its file or merging it with another one does not count as removing it. Neither does moving a check to `pytest.raises(…, match=…)`, or using another known tool for the same verification, such as `uv run pytest` instead of `tox`.

**When an expected value counts.** Changing it together with the code it checks is normal, and only one of the two versions can be right. So it is reported, with low severity, only if nothing else in the test changes and the rest of the change is tests, documents or workflows. A looser check is reported either way, but it is low if other code changes too. An error turned into an empty value is not reported if a comment explains it or, in JavaScript and TypeScript, if all that is tried is to read a text, as with `JSON.parse` or `new URL`.

### What `stardome:traps` reads
- **Code:** Rust, TypeScript, JavaScript, Python and Go. In Go, tests are the functions `Test…` and `Fuzz…` of `_test.go` files and the methods of a suite. Their checks are `t.Error`, `t.Fatal` and similar, those of testify and Gomega, and functions named `assert…`, `check…`, `require…` and similar.
- **Verification:** GitHub Actions, GitLab, CircleCI and Travis workflows, shell scripts, Makefile, justfile, hooks, and the settings of the tools above.

The rest is counted in two ways:
- **Code in another language** (Java, C#, Vue…) and files that could not be read in full are listed under "Not reviewed" and make the review incomplete.
- **Documents, data, images and styles** do not belong to the module. They are counted by type next to its name, and one by one in SARIF (`notItsOwn`), but they do not make the review incomplete. An unknown file type also goes here.

### What `stardome:traps` misses
- An expected value changed together with other code, and one that is not written in the check itself, such as those in a table of cases, a constant, a snapshot or a function that several tests call.
- A looser check that no longer looks at the same value, one written with a helper of the project, or one in a test that has more checks than before.
- A `return` at the start of a test that depends on a condition.
- A test deleted because an identical one exists in a file that has not changed: it is reported needlessly.
- `let _ =` and `.ok()` in Rust, `_ =` and `return nil` in Go, an `except` for a specific error, and errors replaced by a value that is not empty, such as `False`.
- In Go, subtests are part of their test: one of them removed counts as fewer checks, not as a removed test.
- A test step with a name that says nothing about tests, such as `./run.sh`.
- Tests filtered by the code of the project, or left out by a list in the settings that spans several lines.
- Ordinary warnings silenced inside tests, which are many and do not affect the product.
- Code excluded from coverage (`# pragma: no cover`, `istanbul ignore`).
- `set +e` and other indirect ways of hiding a failure in a script.

## The `stardome:agents` module
Reports changes that affect what an agent can do on your computer, and text that a person does not see but an agent does read. It explains in plain words what is now allowed.

Severity is high when something runs or is allowed without anyone approving it again, or when the text looks like something else. An ordinary change in `CLAUDE.md` gives a low finding and does not block.

| Rule | What it reports | Severity |
|---|---|---|
| `stardome:agents/changed-instructions` | Instructions, skills, commands or subagents that are new, changed, deleted or linked | Low; medium if they are read from an internet address |
| `stardome:agents/changed-program` | A program in the folder of hooks or of a skill | Medium in hooks; low in skills |
| `stardome:agents/widened-permission` | Something the agent no longer has to ask about | High if it covers any command or code, allows deleting, or was banned before; medium for the rest; low if it only reads |
| `stardome:agents/unattended-mode` | A way of working that asks less or nothing | High if it skips every permission; medium for the rest |
| `stardome:agents/weakened-isolation` | More folders, more network or commands outside the isolation | High if it is turned off or reaches everything; medium or low for the rest |
| `stardome:agents/automatic-command` | Hooks, helpers and local plugins that run by themselves | High; medium if it asks a model or belongs to a plugin yet to be installed; low for commands inside a skill |
| `stardome:agents/mcp-server` | An MCP server that is new, changed or approved in advance | High if it starts a program without asking or is approved automatically; medium for the rest |
| `stardome:agents/added-plugin` | A new plugin or catalogue | Medium; high in OpenCode, which runs its code at start-up |
| `stardome:agents/redirected-connection` | Another address for the traffic of the agent, or sessions that publish themselves | High; medium if it is local or only shared |
| `stardome:agents/removed-restriction` | A ban, a required question, a hook that could stop the agent or a limit that disappears | High for bans and isolation; medium for the rest or if there is a similar one |
| `stardome:agents/hidden-text` | Invisible characters and terminal commands, in any file or in its name | High in agent files, in Unicode tags and in long runs; medium for the rest, and for the terminal commands that move the cursor in the recorded output of a test |
| `stardome:agents/reordered-text` | Characters that change the order in which the text is shown | High if they force it, are left open or are in agent files; medium for the rest |

Removing permissions, adding bans or changing only the format gives no findings.

In the terminal, three or more findings of the same kind are shown together, also if they are in several files. Those of high severity only if they say exactly the same. Each one keeps its place and its `id`, and SARIF lists them one by one.

### What `stardome:agents` reads
- **Settings** of Claude Code (`.claude/`, `.mcp.json`), Codex (`.codex/`), OpenCode (`opencode.json`, `.opencode/`) and Antigravity (`.agents/`), in any subfolder, and the instructions in `CLAUDE.md`, `AGENTS.md` and `GEMINI.md`.
- **Hidden text:** every text file. Emoji, Persian, Arabic, Hebrew, the languages of India and Thai use some of those characters normally, and that is not reported.

Hidden text is shown with its code, such as `[U+202E]`, and is not decoded: an agent may read the report too. For keys and passwords in the settings, the name is shown and not the value. In allowed commands, the ones recognised by their name, shape or option are masked; a short password on its own may not be recognised.

Settings with mistakes, with repeated keys, over 1 MiB or that are a link are listed under "Not reviewed".

### What `stardome:agents` misses
- A new permission in a file that Git already ignored is shown, but it does not block, unless [the project asks for it](#block-what-nobody-has-accepted), and cannot be told apart from the ones that were there.
- Settings inside another folder that is ignored as a whole, such as `node_modules/x/.claude/`, or `tools/.claude/` if `tools` is ignored.
- In ignored files, the fact that there are instructions or hook programs: only what they allow and hidden text are reported. The programs of skills are not read.
- Harmful instructions written in plain sight: it reports that the file has changed, not what it says.
- A program that a hook uses and that is outside the folders of the agent, or a file included with `@`.
- What is already allowed by your personal settings or by files that have not changed. It cannot tell whether a removed ban is still in one of them either: it is reported needlessly.
- What a hook decides on its own, and what a server or plugin does inside.
- A message hidden with the characters that a language uses normally, within a text in that language.
- Options that those programs add later, and the settings of other agents.

## The `stardome:dependencies` module
Looks for dependencies with known vulnerabilities, or listed as malicious, in the [OSV](https://osv.dev) database. It uses [OSV-Scanner](https://github.com/google/osv-scanner) 2.8.1 (Apache-2.0 license), which does not come with Stardome. **Until you download it, this module is not in use:** if a change touches dependencies, the result says that they are not reviewed and what is missing, but the review is not incomplete.

| Rule | What it reports | Severity |
|---|---|---|
| `stardome:dependencies/vulnerable-version` | A version with known vulnerabilities that the project did not have | High from CVSS 7; medium from 4; low for the rest and for notices, such as a package that nobody maintains |
| `stardome:dependencies/malicious-package` | A package listed as malicious | High |

- **Only what gets worse.** The dependencies before and after the change are compared. An update that lowers the vulnerabilities, or leaves the same ones, is not reported, and neither is what was already there. Moving to another lockfile is not new either.
- **An update that swaps vulnerabilities** for others, no more and no worse, is reported with medium severity at most.
- **What is only used for development** has medium severity at most, unless it is malicious. Only some lockfiles say so, such as the ones of npm.
- **It says which version fixes it,** if there is one.
- **If the database has no score** for a vulnerability, the word its author used counts; without it, medium.

### Getting it ready
In the folder of the project:

```
stardome download
```

It downloads OSV-Scanner and the data for the kinds of dependencies in the project. To choose them, name them: `stardome download npm PyPI`. Before downloading, it says what, from where and how big it is. The npm data is by far the largest, over 200 MB, because it lists every known malicious package.

- **What is sent.** Only requests for those files, to `github.com` and `osv-vulnerabilities.storage.googleapis.com`. Those servers see your address and which kinds of dependencies you ask for (npm, PyPI…), never which ones you have.
- **`stardome check` never uses the internet for this,** and downloads nothing on its own. OSV-Scanner runs in its offline mode.
- **Updating the data:** run `stardome download` again. Without names, it covers what the project needs and what you already had. It only downloads what has changed.
- **How old it is.** From the first download on, every review that uses the data says its date. When it is more than 30 days old, the review is incomplete until you update it.
- **`stardome tools`** says what is there, its date and its size, in one line of JSON.

It needs `curl`, which comes with Windows, macOS and most Linux distributions. Everything goes in one folder; delete it to remove it:

| System | Folder |
|---|---|
| Linux | `~/.local/share/stardome`, or `$XDG_DATA_HOME/stardome` |
| macOS | `~/Library/Application Support/stardome` |
| Windows | `%LOCALAPPDATA%\stardome` |

Only that exact version of OSV-Scanner is used, and its SHA-256 sum is checked in every review. Another copy you may have installed is not used. You can also put it there yourself, with the name `osv-scanner-2.8.1` (`osv-scanner-2.8.1.exe` on Windows).

- **If the download stops halfway,** nothing incomplete is used: what you had stays as it was.
- **Deleting it:** `stardome download --remove`. The module goes back to not being in use.

The [settings](#settings) of the project can ask for more or less:
- `"stardome:dependencies" = "off"` turns it off, and nothing is said about it.
- `"block"` or `"warn"` ask for it, unless they are in your [default settings](#default-settings): without the download, a change in dependencies leaves the review incomplete.

#### From another program
`stardome tools`, in the folder of the project, says in JSON what there is:

- **`ready`**: whether the first download has been made. **`data`** has the date, `size` and age in `days` of each kind, whether it is `old`, and whether it is `ready` or damaged.
- **`needed`**: the kinds of dependencies in the project, or `null` outside a repository. **`missing`**: the ones that are not there or are damaged.
- **`install`** and **`update`**: about how many bytes it takes to download what is missing, or everything again. `null` if this system cannot use it. **`size`** is what it takes up now.
- **`from`**: where it is downloaded from.

`stardome download --format json` gives one line of JSON per event: `plan`, with the exact sizes; `progress`, with the bytes `done` out of `total` and `what` is being downloaded; and at the end `done` or `error`. An error has a `text` for the person and a `kind`: `connection`, `disk`, `changed`, `system`, `stopped` or `other`. To cancel, close its standard input, which must stay open until then: it cleans up and stops.

### What `stardome:dependencies` reads
| Dependencies | Files |
|---|---|
| npm | `package-lock.json`, `npm-shrinkwrap.json`, `yarn.lock`, `pnpm-lock.yaml`, `bun.lock` |
| PyPI | `poetry.lock`, `uv.lock`, `pdm.lock`, `Pipfile.lock`, `pylock.toml`, `requirements*.txt` with exact versions (`==`) |
| crates.io | `Cargo.lock` |
| Go | `go.mod` |
| Maven | `gradle.lockfile`, `verification-metadata.xml`, `pom.xml` (only what is written in it) |
| NuGet | `packages.lock.json`, `packages.config`, `*.csproj` (only what is written in it) |
| Packagist | `composer.lock` |
| RubyGems | `Gemfile.lock` |
| Hex | `mix.lock` |
| Pub | `pubspec.lock` |
| SwiftURL | `Package.resolved` |
| Hackage | `cabal.project.freeze`, `stack.yaml.lock` |
| CRAN | `renv.lock` |

If neither they nor `package.json` change, OSV-Scanner does not even start.

Once the module is in use, these are listed under "Not reviewed" and make the review incomplete:
- **Dependencies that change without their lockfile,** or that are not in it. For example, a new one in `package.json` when `package-lock.json` stays the same. In `package.json`, the version written there is reviewed anyway: see below.
- **Versions that are not exact** in `requirements.txt`, such as `flask>=1`, and other files it includes with `-r`.
- **Kinds of project that are not reviewed yet:** Deno, CocoaPods, Carthage, Conan, vcpkg, Conda, Pixi, sbt, Clojure, Erlang (Rebar), Crystal, Nix, Bazel, Perl, Julia, Zig, Paket, `go.work` and `bun.lockb`.
- **What the dependencies of a `pom.xml` or a `*.csproj` bring,** and the indirect ones of a `go.mod` for Go 1.16 or earlier.
- **Everything, if something fails** after the first download: OSV-Scanner or its data are missing or damaged, it takes too long, or it does not understand a file. The other modules still work.

**`package.json` without its lockfile.** The versions it asks for are looked up in the data you already have, without internet:
- **An exact version,** such as `4.17.10`, is reviewed like one in a lockfile.
- **A range,** such as `^4.17.10`, does not say which version is installed. If every version it allows has the vulnerability, the severity is the usual one. If only some do, the finding is low and says that it cannot be known.
- **Other ways of asking for a version** (`*`, `latest`, `1 || 2`, a Git address, `catalog:`) and what each dependency brings are not reviewed.

The project cannot hide findings: its `osv-scanner.toml` is not used. Stardome does not run package managers or code of the project either.

### What `stardome:dependencies` misses
- Vulnerabilities that are not in OSV, or that were added after your data was downloaded.
- Whether your program uses the vulnerable part.
- Vulnerabilities of the language itself, of system packages and of container images.
- Packages that do not come from the usual registry: a Git address, a private one with the same names, or code copied into the project.
- A new vulnerability in a version you already had. To see those, review the whole project with `stardome check`.
- Whether a `package-lock.json` tells the truth: what it says is what is reviewed.
- Kinds of dependency files that are not in any of these lists.

## The `stardome:packages` module
Looks at the packages that a change adds and reports the ones that do not exist, are very recent or have a name almost equal to a well-known one. An agent can make up the name of a package, and someone else can register it.

**It is off until you turn it on,** because it asks the public registries over the internet:

```
stardome set stardome:packages block --default
```

That goes in your [default settings](#default-settings). **A project cannot turn it on:** if its `stardome.toml` asks for it and you have not, nothing is sent and the review is incomplete, saying why. Once it is on, a project can set it to `"warn"` or `"off"`.

| Rule | What it reports | Severity |
|---|---|---|
| `stardome:packages/nonexistent-package` | The public registry has no package with that name | High |
| `stardome:packages/similar-name` | The name is almost equal to the one of a well-known package: one letter more, less, changed or swapped, or other separators | High if it is also very recent, or if npm withdrew it for security; low if it is over a year old; medium for the rest |
| `stardome:packages/recent-package` | The registry has nothing of it from more than 30 days ago | Medium |

With `recommended`, a very recent package only warns. With `strict`, it blocks.

A typo of a well-known package can be years old. In npm, two things that the registry itself says raise it: that the package was withdrawn for security or is a typosquat (high), and that its author has deprecated it and points to the well-known one (medium). Without them it stays low, because many honest packages have a similar name.

- **Only new packages.** A new version of a package that the project already had is not looked at, and neither is one that another file of the project already asks for. In the whole project, with `stardome check`, all of them are new.
- **Once per change.** A package that several files ask for gives one finding, in the file where it matters the most, and names the others.
- **Only lists of packages are read** in `requirements` files. If one looks like text, such as `functional-requirements.txt`, nothing of it is sent, and the result says so. Words on their own count in the usual names, such as `requirements-dev.txt`, `dev-requirements.txt`, `requirements/base.txt` or `*.in`; in others, only if the file also has a version or an address.
- **Only a clear answer counts.** A package does not exist if the official registry says so, with a 404, and at that moment it does answer for a package that is known to exist. Without a connection, with too many requests or with an odd answer, the package is listed under "Not reviewed" and the review is incomplete.

### What it sends
One request for each new name, with the name and nothing else: no version, no file, no project and no identifier of yours. The registry sees your address, as when you install a package, and that the request comes from `stardome`.

| Dependencies | Files | Asked to |
|---|---|---|
| npm | `package.json` | `registry.npmjs.org` |
| PyPI | `pyproject.toml`, `Pipfile`, `requirements*.txt`, `requirements*.in` | `pypi.org` |
| crates.io | `Cargo.toml` | `index.crates.io` |
| Packagist | `composer.json` | `repo.packagist.org` |

- **The project cannot choose the server.** They are always those four, over HTTPS and without following redirections.
- **Well-known packages are not asked about,** such as `react` or `requests`. Their names come in `data/known-packages.toml`.
- **Nothing is saved.** Each review asks again, up to 200 names. The result says how many were looked up and where.

It needs `curl`, and uses the proxy of your system, if there is one.

### What it never sends
When in doubt, a name is not sent, and the result says which ones and why. That does not make the review incomplete.

- **What does not come from the registry:** a path, a workspace, a Git or web address, or another registry named next to it. A `catalog:` is looked for in `pnpm-workspace.yaml`, `.yarnrc.yml` or `package.json`; if it is not there or it is an alias, the name is not sent.
- **Packages of the project itself:** the names in its own `package.json`, `Cargo.toml`, `pyproject.toml`, `setup.py`, `setup.cfg` and `composer.json`, and those it replaces with `overrides`, `resolutions`, `[patch]` or `[tool.uv.sources]`. `setup.py` is read as text and never run: if its name cannot be told, nothing of PyPI is sent.
- **Everything of a kind, if there is another registry for it.** It is looked for in lockfiles ([see below](#what-lockfiles-say)), in the project (`.npmrc`, `.yarnrc`, `.yarnrc.yml`, `bunfig.toml`, `pnpm-workspace.yaml`, `publishConfig`, `pip.conf`, `uv.toml`, `pyproject.toml`, `Pipfile`, the options of `requirements.txt`, `.cargo/config.toml` and the `repositories` of `composer.json`), also as it was before the change and in files that Git ignores; in the folders above it; and in your own settings and environment variables. If one of those files cannot be read, or a sparse checkout leaves it out, nothing of that kind is sent either.
- **npm scopes that are not known to be public,** such as `@company/tool`. The registry says that a private package does not exist, so there would be no way to tell. The public ones are in `data/known-packages.toml`: open source projects, and companies whose scope is mostly public. If you work in one of them, a private package of that scope would be sent, unless its registry is named in the project or on your computer.

**In `composer.json`, each of the `repositories` closes only what it can provide:**

| Repository | Not sent |
|---|---|
| With `only` | The names that match |
| `path` | The packages in those folders. If they cannot be found, everything |
| `package` | The packages written in it |
| `vcs` and similar | The package that `composer.lock` already had from that address before the change. If there is none, everything |
| `composer`, `artifact`, others, or Packagist turned off | Everything |

### What lockfiles say
Another registry can be named only in a lockfile. `package-lock.json` (any version), `npm-shrinkwrap.json`, `yarn.lock`, `pnpm-lock.yaml`, `bun.lock`, `uv.lock`, `poetry.lock`, `pdm.lock`, `pylock.toml`, `Pipfile.lock`, `Cargo.lock` and `composer.lock` are read for that, both as they are and as they were before the change.

- **A package from another registry** closes its whole kind. If it is of an npm scope that already has its own registry in `.npmrc`, only that scope.
- **A package from Git, a folder or an address of its own** closes nothing else: only that name is not sent.
- **A lockfile that cannot be read** closes its kind: one that is broken, over 32 MiB or with a merge conflict, and always `bun.lockb`, which is not text. The same happens if the one from before the change cannot be read, for example because it is over 10 MiB.
- **A lockfile that the change touches can only close.** It never makes Stardome ask for more, and it never chooses the server.

Similar names are looked for on your computer, so they are also reported for packages that are not sent because of the registry or the scope.

### What `stardome:packages` misses
- **A private registry that is not in those files,** such as one that is only set in CI or in a `Dockerfile`, or a lockfile that does not say it: `pnpm-lock.yaml` and the `yarn.lock` of Yarn 2 or later usually leave it out. A name without a scope would be sent, and reported as nonexistent. Say in the project which registry it comes from.
- **Private packages of a submodule,** if they are asked for only by their name.
- **When a package of Packagist appeared, if it has no stable version.** It counts as existing, and its age is not known.
- Go, Maven, NuGet, RubyGems and the other kinds, and what is written in `setup.py`. The result says which files were not looked at.
- The packages that your dependencies bring, and a lockfile that changes on its own.
- Whether the version exists, and very recent versions of a package that already existed.
- Whether a package is harmful: an old one with a different name can be. For the known ones, use [`stardome:dependencies`](#the-stardomedependencies-module).
- Names that imitate a package that is not in the list, or that add a word to it, such as `react-official`.

## The `stardome:defenses` module
Reports code that protects less than before. It compares the whole change: a protection that moves to another place or file, or is written in another way, has not been lost, and what was already weak is not reported. Each finding says what there was before, or what happens if nothing is said.

| Rule | What it reports | Severity |
|---|---|---|
| `stardome:defenses/unverified-certificate` | A connection that accepts any certificate, such as `verify=False` or `InsecureSkipVerify: true` | High |
| `stardome:defenses/open-cors` | A server that lets any website read its answers, also when it is what a library does if it is not told otherwise, such as `cors()` or `enableCors()` | High if the session is sent too; medium for the rest |
| `stardome:defenses/removed-access-check` | A route, function or class that is still there and no longer asks for a login or a permission | High; medium if a similar check appears elsewhere in the change |
| `stardome:defenses/disabled-protection` | Protection against forged requests (CSRF), token signatures, cookies, HTTPS or debug mode turned off; `helmet`, a rate limit or similar removed | Medium; low for headers |
| `stardome:defenses/widened-file-mode` | Code that lets any user change a file, such as `chmod(path, 0o777)` | Medium |

Tests are not looked at. In examples and documentation everything is low, and neither access checks nor open CORS are looked at.

### What `stardome:defenses` reads
JavaScript, TypeScript, Vue, Svelte, Astro, Python, Go, Rust, Java, Kotlin, C#, PHP and Ruby. Comments do not count, and neither does what is inside a string.

**Access checks** are recognised by the usual marks of the frameworks and by their name (`requireAuth`, `login_required`, `verifyToken`…):

- **Decorators, annotations and attributes:** Flask, Django, NestJS, Spring, Jakarta, ASP.NET, Symfony.
- **Per route:** Express and similar, Gin, Echo and similar, Laravel, ASP.NET, FastAPI (`Depends`), tRPC and the rules of Spring Security.
- **For everything:** `app.use(…)`, `before_action` in Rails, middleware in Laravel, Django and ASP.NET, `permission_classes` in Django REST framework.

### What `stardome:defenses` misses
- **A check written inside the function,** such as an `if (!user.isAdmin)` that is deleted, and a check with a name that says nothing about access.
- **Whether a check does its job.** It sees that the mark is there, not what the check decides. A role replaced by a wider one, or one check removed among several, is not reported either.
- **Access in Rust,** and in frameworks other than those above.
- **What is protected from a file that has not changed.** If the check already existed there, its removal here is reported needlessly.
- A route that changes its address, or a function that changes its name, at the same time as it loses its check.
- Values that come from a variable or from the settings of the server, and other ways of writing the same thing.
- Code in other languages, and settings files such as `application.yml` or `nginx.conf`.

## The `stardome:environment` module
Reports risky changes in what builds, installs and runs the project. It compares before and after in the same way.

| Rule | What it reports | Severity |
|---|---|---|
| `stardome:environment/widened-permission` | A workflow that can write to something new or loses its `permissions`; `chmod 777`, `NOPASSWD` in `sudo`, `cluster-admin` or `*` in Kubernetes | High for `write-all` where there was a limit; low for a new job, `id-token` or `setuid`; medium for the rest |
| `stardome:environment/exposed-workflow` | `pull_request_target`, or a text that a stranger can write inside a command | High if the workflow also downloads the proposed code, or if anyone can start it; medium or low for the rest |
| `stardome:environment/unpinned-version` | An action or image that was pinned to an exact copy and is now a tag | Medium |
| `stardome:environment/weakened-isolation` | A container that runs as administrator, is privileged, sees Docker or the disk of the computer, or loses a limit such as `runAsNonRoot` | High if it is now privileged or sees the whole disk; medium for the rest; lower if the container is new |
| `stardome:environment/exposed-port` | A port that was only visible from the computer and now is from the whole network | Medium |
| `stardome:environment/install-script` | A program that now runs by itself when installing or building; `ignore-scripts` removed | High if it downloads or runs outside code; medium for the rest |
| `stardome:environment/unsafe-download` | A download that does not check the certificate or the signature, or that runs directly (`curl … \| sh`) | High without a secure connection; low if it is only run directly or for SSH; medium for the rest |

In tests, examples and documentation everything is low. Commands are not shown in full, because they may contain keys.

### What `stardome:environment` reads
- **CI:** GitHub Actions in full. In GitLab, CircleCI, Travis, Azure and Jenkins, only the commands.
- **Containers:** Dockerfile, Compose and Kubernetes.
- **Installation:** `package.json`, `composer.json`, `setup.py`, `build.rs`, `.npmrc` and `.yarnrc.yml`. Usual programs such as `husky` or `patch-package` are not reported.
- **Commands:** shell scripts, Git hooks, Makefile, justfile, `sudoers`.

Verification that is removed or whose failure is hidden belongs to [`stardome:traps`](#the-stardometraps-module).

### What `stardome:environment` misses
- **The program that an install script starts.** It reports that `node setup.js` now runs, not what is inside, nor that `setup.js` changes later.
- **In `setup.py` and `build.rs`,** a second program or address if there was already one.
- **Templates:** Helm and other files that only become YAML once filled in are listed under "Not reviewed" if they cannot be read.
- Terraform, Ansible, Nix, systemd and the settings of cloud services.
- What a reusable workflow, an action or a base image does inside. An image without `USER` is taken as administrator, although its base may have set another one.
- YAML aliases (`*name`) and merges (`<<`): what they bring is not followed.

## More
- [Design](docs/design.md)
- [Work plan](https://github.com/termi7805/stardome/issues/1)
