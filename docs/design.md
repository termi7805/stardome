# Stardome design

## Purpose
To make the code that agents write arrive with fewer security failures, and to let people see those failures before approving it.

Existing tools already do a good job of finding secrets and vulnerable dependencies. Stardome uses them and adds what tends to go wrong when an agent writes code. Whether nobody else offers this is still to be checked, and will be before announcing it ([#8](https://github.com/termi7805/stardome/issues/8)).

## Principles
1. **No AI for detection.** The same change always gives the same findings.
2. **Local.** The review is done on the computer, and nothing of Stardome sends the code anywhere. Whatever needs the internet says so, and is off until it is asked for. The exception is a module of your own: if you approve it with network, it can [send away the code it receives](own-modules.md#what-a-module-can-still-do).
3. **Only what is new.** Stardome reports what the change introduces. What was there before is reviewed on request.
4. **The agent does not judge itself.** It cannot relax the rules or silence its own findings.
5. **No false guarantees.** Stardome says what it has reviewed and what it has not. It never says that the code is safe.
6. **Optional.** It works on its own, and nobody has to have it.

## How it works
```mermaid
flowchart LR
  G[Before and after<br>the change] --> M[Modules]
  C[Settings of<br>the base branch] --> M
  M --> U[Join and remove<br>duplicates]
  U --> N[Separate<br>what is new]
  N --> D[Apply<br>dismissals]
  D --> T[Terminal]
  D --> S[SARIF]
```

```
stardome init             creates the settings
stardome check            reviews the whole project
stardome check --changes  reviews only what is new
stardome explain <rule>   explains a finding
stardome test             tries your own rules with their examples
stardome ignore <id>      dismisses a finding, with a reason
stardome approve <module> shows what a module of your own runs, to approve it
stardome add user/module  brings a module from Git, with its version pinned
```

## Modules
| Module | What it detects | With what |
|---|---|---|
| `stardome:secrets` | Passwords and keys | Our own, with the rules of Betterleaks |
| `stardome:traps` | Removed tests, silenced warnings, swallowed errors | Our own |
| `stardome:agents` | Changes in instructions, hooks, permissions and MCP; hidden text | Our own |
| `stardome:dependencies` | Versions with known vulnerabilities | OSV-Scanner |
| `stardome:defenses` | Weakened protections | Our own |
| `stardome:environment` | Risky changes in CI, Docker and install scripts | Our own |
| `stardome:patterns` | Injection, weak cryptography and similar | Opengrep |
| `stardome:packages` | New dependencies that do not exist, are very recent or have a misleading name | Our own, with internet |

The first version has `stardome:secrets`, `stardome:traps`, `stardome:agents` and `stardome:dependencies`. Those four, `stardome:defenses`, `stardome:environment` and `stardome:packages` already work: [`stardome:secrets`](modules/secrets.md), [`stardome:traps`](modules/traps.md), [`stardome:agents`](modules/agent-settings.md), [`stardome:dependencies`](modules/dependencies.md), [`stardome:defenses`](modules/defenses.md), [`stardome:environment`](modules/environment.md) and [`stardome:packages`](modules/packages.md). Their rules are in those pages.

**Names.** The `stardome:` prefix is reserved for the official modules: Stardome refuses to start with any other module that uses it. A rule is named after its module, as in `stardome:traps/empty-test`. The names of rules and settings are always in English; the messages, in the language of the person.

### What a module receives and returns
It receives the changed files, each with its before, its after, and the added and removed lines. In the whole project, everything is new and there is no before. It returns findings with file, range, severity, rule, explanation and fix, the list of what it could not review and the list of what does not belong to it.

- **It does not have to know what is new.** Stardome calls it again with the previous version of those files and discounts the findings that were already there.
- **It can be asleep** (`is_asleep`) while something it needs has never been downloaded. Unless the settings ask for it by name, it does not run: it says which files it would have read (`waits_for`) and what it needs (`needs`), and that goes in `pending`, apart from the findings and from what could not be reviewed.
- **It can compare on its own.** In that second call, the change is marked as `starting`. A module that has already compared before and after, such as `stardome:dependencies` or `stardome:defenses`, returns nothing then.
- **The range must include what makes the finding unique.** For a disabled test, that is the mark and also the function: if only the mark were reported, disabling another test would look like the same finding moved.
- **It can say where a finding comes from.** If the line has changed but the finding is the same, the module gives the place where it was (`was`). Stardome only accepts it if the previous version had a finding of that rule at that point.
- **What disappears is reported in the previous version.** A deleted test can only be seen by comparing. The second call has no before, so that finding is always new.
- **What it could not review and what does not belong to it are different things.** The first makes the review incomplete. The second is counted in the result, so that a document neither makes it incomplete nor seems reviewed.
- **It says what else matters** (`detail` and `context`), so that a [dismissal](#dismissals) stops counting if it changes.
- **It declares its rules** (`rules`). They are used to check the settings, and a test fails if any of them lacks an explanation. Adding a module takes only one line in the registry, `modules()`, and the texts of its rules.
- **It can add remarks** (`remarks`): what the person should know even if everything went well, such as how old the data is.
- **It gets binary files too.** A null byte cannot be a way to hide something.
- **It has a time limit.** If it starts another program, it must stop it when time runs out.
- **It can get ready before starting** (`prepare`). That is the only moment when it can ask the person something, and it does not count towards the time limit.

## Findings
- **Fingerprint.** It comes from the rule and the text of the reported lines, leaving out indentation, line endings and empty lines. Two identical findings in a file are told apart by their order. It does not include the name of the file, so that it survives a new name: what identifies a finding is the file plus the fingerprint.
- **New.** A finding is new if it has no match in the previous version. The match is looked for first in the same line, then in the same file and finally in the other changed files. Copying code that has a finding does count as new.
- **Blocking.** With the `recommended` profile, new findings of high severity block. In the whole project, all those of high severity do. This can be changed in the [settings](#settings).

## Files ignored by Git
Only agent settings are reviewed, and only the module that asks for them receives them (`reads_ignored`).

**What counts as new.** Git does not keep the previous version of an ignored file, so there is no way to know. Stardome says so: it always shows what is there, without marking it as new and, unless the project asks for it, without blocking. It is new, and blocks, if the file is ignored since this change: Git had it before, or would not ignore it with the `.gitignore` files of the base. Git itself is asked, with the `.gitignore` files of the base copied to a temporary folder that is deleted at the end.

A `.gitignore` that is itself ignored has no date, and neither do `.git/info/exclude` or the global ignore file: they do not make a file new.

| Discarded option | Reason |
|---|---|
| Keeping a fingerprint of what has already been seen outside the project | The agent works as the same user: it can write that file, or run `stardome check` and have its own work taken as seen. Besides, the same change would give different findings on each computer, and simultaneous runs and damaged files would have to be handled |
| Always blocking what is serious | A permission granted months ago would block every run, and people would end up not using Stardome |
| Using the date of the file | It changes with every new permission, does not say which one it is, and can be forged |
| Blocking by default what the person has not accepted | It would affect the whole team, because each person has their own file. It is an option, `ignored_settings`, off by default. [Each permission can be accepted](#dismissals), and then it does not block |

**Kept apart from the rest.** Ignored files are compared separately from the ones Git tracks. A ban removed from a tracked file is reported even if it is in an ignored one, because everyone else loses it.

**What is looked for.** Git gives the ignored files and the folders that are ignored as a whole, without going into them. Stardome only goes into those of agents, without following links or entering other repositories or `node_modules`, shallowest first and with a limit of 100,000 files.

## Dismissals
They are explained in the [Dismissals](dismissals.md) page. These are the reasons behind them.

**Only the base branch counts.** An agent can run `stardome ignore` and write a convincing reason. What it cannot do is make it count in its own change: it is reported with a high finding, and whoever takes it to the base branch accepts it. Without a clear base branch none is applied, unlike the settings, because there is no way to know who wrote them.

**They are compared with the latest commit of the base.** An entry that is already there is not reported even if the branch is old. An equal or stricter entry is fine; extending the date, raising the severity or changing the reason makes it new.

**The fingerprint of a dismissal is not the `id`.** The `id` only looks at the rule and the reported lines, and that is not enough: the same permission can be in another agent, and the swallowed error can be a different one. The fingerprint adds what the module declares about each finding:
- `detail`: what was judged and cannot be seen in the lines.
- `context`: the surrounding range that matters. If it is over 16 KiB, the whole file counts.

The order of the finding and how many identical ones there are count too. Otherwise, adding an identical one above would be enough for the dismissal to move to the new one. Findings without a line use the whole file.

**The rule is not part of the fingerprint.** It is in plain sight in `rule`. Renaming a rule only means changing that field.

**Findings about the settings or the dismissals are never dismissed.** They only show up while the change is not in the base branch, so dismissing them saves nothing, and it would open the door without anyone seeing it.

| Discarded option | Reason |
|---|---|
| Adding a salt to the fingerprint, or making it slow to compute | The salt would be in the same file, and a short password can be tried just the same. It is simpler to save nothing that Git does not already have |
| Following renames by the similarity between files | An agent could take a secret from the tests to the product with a similar file |
| One file per dismissal | There would never be conflicts, but it is harder to review. Entries are sorted, and only clash if they fall in the same place |
| Comments in the code | Whoever makes the change can write them |

## How secrets are looked for
The engine in `src/secrets/engine` runs the rules of Betterleaks with our own code. They are copied without changes into `data/rules.json`, so a new version is imported, not rewritten.

1. **Words.** One pass over the text says which rules can match, by their keywords.
2. **Patterns.** Only those rules look for their pattern. They are written for Go: `pattern.rs` translates them so that they count characters and treat classes as Go does.
3. **Filters.** Each rule says in a small language when to discard what it found: entropy, known examples, or how normal the text is, measured with a token table. `expr.rs` reads that language.
4. **Decoding.** If there is base64, hexadecimal, `%41` or `\u0041`, it is decoded and looked at again, up to five times. The place given is always that of the original file.
5. **Precedence.** If two rules see the same value, the more specific one stays.

- **With a neutral name.** The rules see `0/file.js`: only the type is kept. A name like `jquery.js` cannot make them skip the file.
- **Within the time.** The limit is also checked inside each file. If it runs out, the module fails and the review is incomplete.
- **A rule that is not understood is never quiet.** If a pattern cannot be used, the module fails and the review is incomplete.
- **Fallback values go twice.** Each file with values such as `a || "…"` or `${A:-…}` is followed by another one that only has those values, written as `A = "…"`. The findings are taken back to their place in the first one, and a value seen in both is reported once.
- **After the rules.** The rules are not edited, so what they get wrong is corrected later: `private.rs` looks for the body of private keys, and `harmless.rs` leaves out the hashes of lock files and the references. What they discard is as narrow as possible, because whoever makes the change could write it to hide a secret. When in doubt, the severity goes down instead.
- **Only the type, the position and a digest leave the engine.** The digest tells whether the same value was already in the same file. It is only kept in memory: no output has it. The secret is discarded in the module.

### Importing another version of the rules
You need the source of that version of Betterleaks, its program and Go. Unpack and use them outside this repository.

1. `scripts/import-rules <source>` writes the rules, the token table and the notice of Betterleaks in `data/`. It stops if the rules use something that the engine does not know.
2. `scripts/import-cases <source> <program>` writes the official test cases in `tests/data/cases.jsonl`. It changes every key for an invented one and saves the text reversed, so that other scanners do not take it for a key.
3. `cargo test --lib secrets` checks that every rule is understood and every case finds what it must.
4. Compare with the program itself over real projects. It lists what one finds and the other does not, and fails if anything is lost:

```
STARDOME_BETTERLEAKS=<program> STARDOME_SAMPLES=<project>,<project> \
  cargo test --release --lib finds_nothing -- --ignored --nocapture
```

Samples can be Git projects or `.jsonl` files with an `input` and a `path` in each line. Then change the version in the page of [`stardome:secrets`](modules/secrets.md).

## How dependencies are reviewed
1. **Files.** The name of each changed file says whether it is a lockfile, a file that asks for dependencies, or a kind that is not reviewed. Without lockfiles or `package.json`, nothing else is started.
2. **Copies.** The lockfiles, before and after the change, are written to a private temporary folder, each in its own numbered folder and with a fixed name. For a `package.json`, a lockfile is written with the lowest version that each new or changed dependency allows. Nothing else of the project is there.
3. **OSV-Scanner** runs once for all of them, without internet, with an empty environment and with an empty settings file that replaces any other.
4. **Comparison.** What it finds in each lockfile is compared with what the previous version had, by the identifiers of each vulnerability and their aliases. Only what was not there is reported.
5. **Place.** OSV-Scanner does not give the line. Stardome looks for the name and version in the lockfile, and reports the whole file if it cannot find them.

- **One finding per package and version,** and not one per vulnerability: the fix is the same for all of them. The vulnerabilities are its `detail`, so a [dismissal](#dismissals) stops counting if a new one appears.
- **Nothing is taken for granted.** An error, an unknown message or an unexpected answer from OSV-Scanner makes the review incomplete.
- **A lockfile is only believed about itself.** If a file that asks for dependencies changes, its new names must be in the lockfile that covers it, in its folder or in one above.
- **A range is not a version.** `^4.17.10` allows 4.17.10 and later ones. If the lockfile does not say which one is installed, a vulnerability is only taken as certain when it reaches every version of the range: the version that fixes it is outside, or there is none. Otherwise the finding is low and says so.
- **`requirements.txt` is filtered first.** OSV-Scanner takes `a>=2.0` for version 2.0 and reports vulnerabilities that may not be there. Only exact versions are given to it, and the rest is listed under "Not reviewed".
- **The data is checked.** Its size and sum are written down when it is downloaded and checked in every review. Its date is when it was last confirmed to be the latest.

### Changing the version of OSV-Scanner
In `src/dependencies/toolbox.rs`, change the version and the size and SHA-256 sum of each system, from the `SHA256SUMS` of its release. Then run the tests with the real program, after `stardome download` for npm, PyPI, crates.io and Go:

```
STARDOME_DATA=<folder that has stardome/ inside> \
  cargo test --test dependencies the_real_scanner -- --ignored
```

## How new packages are looked up
1. **Names.** The files that ask for dependencies are read as in `stardome:dependencies`. Only names that no file of the project had count.
2. **What is private.** `src/packages/sources.rs` looks for other registries, and `locks.rs` for the ones that only a lockfile names, `setup.rs` for the names in `setup.py`, and `declared.rs` for what comes from another place. What is left, and is not a well-known name, is asked.
3. **Requests.** `curl` runs once for each name, a few at a time, with limits of time and size and without the settings of `curl` itself. The name must have the usual characters of its registry before it becomes part of an address.
4. **Check of the answer.** It must be about that package. If there is a 404, one more request asks for a package that exists: a network that answers 404 to everything is not believed.

- **The date is the one the registry writes.** Packagist also gives the date of the commit, which its author chooses: it is not used.
- **Settings only close.** The worst that a project can do with its files is to keep a name from being looked up, and that is always said.
- **Lockfiles are read before and after the change,** with limits of size for each one and for all of them. The only thing in them that avoids closing is which package a `vcs` repository of Composer provides, and for that only a lockfile that the change has not touched counts.
- **Old typos of npm are raised only by what the registry says,** in the same answer that gives the date. The age, the number of versions or the lack of a description do not tell a trap from a small honest package.
- **A package is told once** by `findings::group`, after the settings and dismissals of each place are known. If the module did it, an exception for one folder could hide the package in another.
- **The person turns it on, and nobody else.** `Settings::consents` only looks at the default settings of the person. The settings of a project count for everything else, but those of a repository that was just cloned were written by someone else, and here they would make this computer send something.
- **The list of well-known names is our own.** It is in `data/known-packages.toml`, written by hand. A name in it is taken as existing, so only add names you are sure of. Similar names are only looked for from five characters on, and not within the same scope or vendor.

## Settings
Profiles, modules and exceptions are in [Settings](settings.md), and there is a page for [your own rules](own-rules.md) and another for [your own modules](own-modules.md).

```toml
profile = "recommended"

[modules]
"stardome:secrets" = "block"
"stardome:traps" = "warn"
"stardome:patterns" = "off"

[modules."company:review"]
command = "python3 security/review.py"

[[rules]]
id = "no-http"
text = "http://"
in = "src/**"
severity = "medium"
message = "Use https for connections"
```

**Where they come from.** From the latest commit of the base branch, and not from the point where the branch split: otherwise, starting from an old commit would be enough to get laxer settings back. The finding about `stardome.toml` itself does compare with that common point, to report only what the change does.

**The default settings of each person.** They are in their configuration folder, outside any repository. Each setting is looked up on its own: the project, then the person, then the usual value.

- **The project wins, even if it asks for less.** Its settings are in the base branch, so a person accepted them, and a default is for what a project does not say. It is not quiet: the result says what asks for less than the default.
- **A change is compared twice:** with the default of the person and without it. The first one sees that a project leaves a stricter default. The second one sees what is lowered for everyone else, even if on this computer nothing changes. Either is enough for the high finding.
- **The default can ask for less than usual,** because it is what the person wants. An agent with access to that folder could write it too, so every review says so.
- **A default that cannot be read makes the review incomplete,** as with the project. The usual values are used instead, and nothing passes for clean.
- **No exceptions.** A path means something different in each project, and an exception that nobody sees in the repository would hide findings from its owner.
- **Asking for `stardome:dependencies` only counts in the project.** By default, it would leave every project incomplete until the first download.
- **Its place is shown from `~`,** without the name of the person, because results are shared.
- **The file can be a link,** unlike `stardome.toml`: nobody else puts it there, and many people keep their settings that way.

**In the whole project.** The base branch rules there too. Using the settings in the folder would let an agent turn findings off just by writing the file. In exchange, trying out some settings means taking them to the base branch.

**What is turned off is not forgotten.** A finding turned off in a folder counts as new if the code leaves it: nobody had seen it.

**What is not available is not kept quiet.** Asking for a module that does not exist yet makes the review incomplete. Turning it off does not.

**A name that is not known is a mistake.** It is reported with its line, and nothing in the file is used. If it is a former Spanish name, or an official module without its prefix or its quotes, the message gives the right one.

There are two ways to extend Stardome:
- **Your own rules:** a text to look for and a message. They do not run code.
- **Your own modules:** any program that receives the changes and returns SARIF. They need approval and run isolated.

### How your own rules work
They are one more module, `rules`, that only exists if the project has any. It is made in each review with the rules of the base branch, so everything else (what is new, levels, exceptions, dismissals and results) needs nothing special.

- **`text` and `pattern` are two settings,** and not one that guesses. In a text such as `a.b(`, nobody has to know what is special in an expression.
- **The expression cannot block the review.** `regex` has no look-around or backreferences, its size is limited, and the time limit is checked between matches. A rule that runs out of time leaves the review incomplete and gives its name.
- **A mistake is never quiet.** The rules are read with the rest of the settings: with a mistake, nothing in the file is used and the review is incomplete. An expression that matches an empty text is a mistake too.
- **An agent cannot loosen them.** Removing a rule, or changing what it looks for, when, where or to a lower severity, gives `configuration/lowered`, even if the new expression could be stricter: there is no way to know. Adding a rule, reaching more files or raising the severity does not.
- **The message says that it comes from the project,** so that it does not pass for an explanation of Stardome. It is cleaned like any other text of the repository, and what was matched is not repeated in it, because it could be a secret.
- **What it looks for is the `detail` of the finding.** A dismissal was about that, and stops counting if it changes.
- **Only in projects.** In the default settings of a person, their findings would not be explained by anything in the repository.

### How your own modules work
What they receive and answer is in [Writing a module](writing-a-module.md). In a review, each one is one more module, so what is new, levels, exceptions and dismissals need nothing special.

**What it has to resist:**

| Threat | Answer |
|---|---|
| A project that nobody knows brings a module | Nothing runs without an approval, which is outside the project. The review is incomplete, never clean |
| The module is malicious, and somebody approved it | It only has the files under review and its own. No home folder, variables, network, rest of the project or anything to write in that stays. It ends with everything it started |
| The module may reach a site, and tries to reach others | It has no network of its own. Its only way out is a socket to Stardome, which stays outside the isolation and decides each connection |
| An agent changes the module or its settings | The base branch counts, for the settings and for the files. When the change gets there, what was approved is no longer the same, and it asks again. Removing it or changing what it runs gives `configuration/lowered` |
| An agent wants to approve it | Nothing in the project can. The code of `--confirm` comes from the whole content, so it does not approve something that changed in between. An agent that runs as the person, without isolation, can still do it |
| The answer is hostile | It has limits of size, depth and number. Its rules are always under its name, its paths are looked up among the files it was given, and its text is cleaned and says who wrote it |
| A module from Git is not what it was | The commit is pinned, and the saved files are checked against it, up to the identifier of the commit, before each use |

- **Only its own files are in `/module`.** If it needs another one of the project that is not in `command` or `files`, it does not find it and fails. That is how what was approved is all it runs of the project.
- **A program that only the system can change is approved by its place,** and not by its content: otherwise, every update would ask again. If others can write in it, its content counts too. The programs in the home folder are not used.
- **It receives the changed files, not the project.** Ignored files, which usually hold the keys, never reach it.
- **The limits are checked before starting.** `systemd` accepts them even where the kernel does not apply them; in that case it does not run.
- **The last five approvals count.** With only one, somebody who changes branch would be asked every time, and would stop reading.
- **The network of a list of sites is a proxy outside the isolation.** The module runs without network, as if it had none, and gets one socket. Stardome listens on the other side, in its own process, and only accepts `CONNECT` to a name of the list on port 443. It resolves the name itself, each time, and connects to the very address it has checked, so a name that changes in between leads nowhere else. If any of its addresses is not public, belongs to this computer or is in a network this computer is connected to, it is refused. IPv6 is not used, which also leaves out the addresses that hide an IPv4 one.
- **Usual tools need a port, not a socket.** The same executable of Stardome, started inside the isolation, passes `127.0.0.1:3128` on to the socket. It decides nothing: a module that stops it, replaces it or talks to the socket directly finds the same limit.
- **The name of the encrypted connection is checked too.** The first message of TLS has to carry the name that was asked for. Without it, with another one or with a hidden one (ECH), nothing is passed on. The rest is not opened: that would need a certificate of ours in the module, and Stardome would see its keys. That leaves out another site behind the same server, asked for inside the encrypted part (domain fronting), what is sent to an accepted site, and whether the module checks the certificate.
- **What the module sends to the proxy is hostile.** The request and the first message have limits of size and 10 seconds each, and there are 32 connections at once. Everything is closed when the module ends, whatever state it is in.
- **What was refused is said with its name or address only,** cut and cleaned, and the first five. A path or a header could hold code or keys. A direct attempt, without the proxy, has no route and is not seen.
- **If the limit cannot be set up, it does not run.** It never falls back to the whole network.
- **`stardome add` does not follow redirects or use the Git settings of the person.** The place shown is the one it comes from. That leaves private modules out.
- **The official modules do not use the format in a normal review.** Copying the files and starting programs would make it slower, and would leave it without them where there is no isolation. The format is tested with `stardome module`, which gives `stardome:traps` through it, isolated, and has to find the same.

| Discarded option | Reason |
|---|---|
| Running it without isolation if the person accepts | It is accepted once, without thinking, and then any later change of the system would go unnoticed |
| Asking for the approval during the review | Reviews are usually started by another program, and nobody would be there to read it |
| Approving a name or an author | What matters is what runs, and it changes without the name changing |
| Asking for a terminal to approve | An agent can open one, and Stardust could not show it in its own window |
| Limiting the sites with rules of a firewall by address | The addresses of a name change and are shared, DNS would stay open to send data, and it needs more privileges |
| A list of sites with wildcards | Whoever can create a name under the domain, which many services allow, would be in the list |
| Opening the encrypted traffic to check all of it | Stardome would see the keys and content of the module, and programs with their own certificates would fail |
| Giving it the whole project | It is easier for some tools, but it hands over ignored files and code that nobody approved |

## How the history works
What is kept and how it counts is in [History and guidelines](history.md). This is the reason for it.

- **Off until it is turned on.** A review leaves nothing on the computer unless the person asks. The switch is a file in the folder of the history and not a setting of `stardome.toml`: a project must not be able to turn it on or off, and an older Stardome would refuse default settings with a key it does not know.
- **It counts per rule and branch, not per finding.** Telling findings apart needs a fingerprint of the line, and that lets someone check whether they guessed a short password, also after the secret is gone from the repository. With only the number of findings of each rule, there is nothing to check. In exchange, one that is fixed at the same time as another appears is not noticed: it counts less, never more.
- **What was seen is only forgotten after a complete review with the same base.** Otherwise a module that failed, or another `--base`, would make everything count again.
- **What repeats is measured in changes.** Forty ignored errors in one change are one occasion, not forty.
- **How many changes were reviewed is kept too.** Without it, an agent that works more would seem worse.
- **One file per project,** written whole under a lock and put in place at once. A damaged file, or one from a newer version, is never overwritten.
- **No AI writes guidelines when they are used.** They are in `data/guidelines.toml`, reviewed like the code, and each rule is in one at most.

## Security of the tool itself
- It reviews code that may be hostile: it does not build it, does not run it and does not trust the settings that the change brings.
- It reads the repository with basic `git` commands, which do not run filters or diff programs, and overrides whatever its configuration could launch. Stardome reads the files itself, without following links.
- On Windows, it does not run Git in a repository that leads to [another computer](#network-paths-on-windows).
- It cleans the text that comes from the repository so that it cannot alter the terminal or change the order of what is read.
- OSV-Scanner, the only external tool of the official modules, has a pinned version and is checked to be the authentic one every time. The internet is only used by `stardome download`, `stardome add`, `stardome:packages` if you turn it on, and your own modules that you let use it.
- Secrets that are found are always shown masked.
- An incomplete review counts as incomplete, not as clean.

### Network paths on Windows
When a program opens a path such as `//server/share`, Windows may sign in to that server on its own, and send it the name of the person and the hash of their password. The `.git` that comes inside a hostile folder can make Git do it. Cloning does not bring those settings.

That is why, on Windows, Stardome looks at the repository before running Git, and reads its settings and links without opening where they lead:

- `include.path` and `includeIf`, with everything they include, whatever their condition.
- `core.hooksPath`, `core.attributesFile`, `core.excludesFile`, `core.worktree`, `core.fsmonitor`, and any other setting with a network path, except those Git only keeps as an address, such as `remote.origin.url`.
- `config.worktree`, `commondir`, the alternates, the other worktrees and a `.git` file that points elsewhere.
- Every link in the project and in its `.git`, also when it goes through others.
- The repositories inside the project.

If anything leads to another computer, it reviews nothing, says what and where, and ends with [code 2](usage.md#exit-codes), without a result. It does the same if it cannot read or understand something of the above. A project in a network folder that you have chosen, also one of WSL such as `\\wsl.localhost\Ubuntu\home`, is reviewed, and it can lead to that same shared folder but not to another.

What it does not cover:

- A letter such as `Z:` that you have connected to a network folder counts as part of your computer. It only leads to the server you chose.
- Your own Git settings, outside the project, are not looked at.
- A program that changes the repository after it has been looked at.
- Inside WSL, Stardome is the Linux program and does not look: there, `//server/share` is an ordinary folder. What Windows does with a link of a disk such as `/mnt/c` that leads to another computer has not been checked.

## With Stardust
Stardome detects. Stardust, a program to work with coding agents, knows which agent made each change, shows the findings next to the line, asks for the fixes and repeats the review. With the [history](#how-the-history-works) that Stardome keeps, it shows which failures repeat and lets the person accept guidelines.

Stardome does the work: it reviews, groups, sorts and writes the texts. Stardust only runs it and shows its [short result](json.md) next to the code, so it stays light. Stardust works the same without Stardome, and Stardome does not depend on Stardust.

## Known limits
- It is not good at finding logic failures or badly planned permissions.
- It can give false findings and leave problems undetected.
- Whoever can write in `.git` can move the base branch or hide new files with `.git/info/exclude`; if they are agent settings, they are shown but do not block. To avoid the first, give the commit with `--base`.
- Whoever can write in the configuration folder can change the default settings, also to turn on `stardome:packages`. Every review says what they lower. A repository that holds that folder, such as one with the personal settings of a computer, does not get a finding for it.
- Whoever can write in the data folder of Stardome can change the vulnerability data together with its written sum and date. That sum tells damage, not deceit. OSV-Scanner itself cannot be changed that way: its sum is inside Stardome.
- Whoever can write in the data folder can also change the history, and accept guidelines. Nothing in the project can.
- The defense against [network paths on Windows](#network-paths-on-windows) has limits. It has been tried on Windows Server 2025 and Windows 11, where Git connects with most of these settings and Stardome with none.
- Stardome calls Git with `--git-dir=.git`, and with that Git does not check who owns the repository (`safe.directory`). A repository of another user that `git status` refuses to open is reviewed without a warning. What its configuration could launch is overridden, as explained in [Security of the tool itself](#security-of-the-tool-itself).
- The tests run on Linux, macOS and Windows, each on x86_64 and arm64, on the machines of GitHub. Those of your own modules only run on Linux. WSL has not been tried ([#2](https://github.com/termi7805/stardome/issues/2)).
- A module of your own that you have approved is code that runs on your computer. [What it can still do](own-modules.md#what-a-module-can-still-do) has a section of its own. The isolation depends on the system.
- Whoever can write in the data folder can approve a module. Nothing in the project can.

## Decisions
| Decision | Reason |
|---|---|
| Rust, a single executable | Easy to install on Linux, macOS and Windows |
| SARIF as output | It is a standard that other tools already read and write |
| Using the installed `git`, hardened, and not a library | It understands every type of repository with far fewer dependencies. The attack tests check that it runs nothing from the project |
| Findings that do not block end with code 0 | Another code would stop the hooks and scripts that use Stardome |
| Our own reader for `stardome:traps`, and not tree-sitter | The rules need to tell code, comments and strings apart, and to know where each block starts and ends, not the full tree. Our own reader adds no dependencies or C code reading hostile text, and needs no C compiler on each system. In exchange, it does not understand the whole grammar: if something does not add up, it says so |
| `stardome:traps` and `stardome:agents` give at most 1000 findings per file, the serious ones first | A hostile 3 MB file produced hundreds of thousands and used up the memory. If the limit is reached, the review is incomplete |
| In `stardome:agents`, high severity is for what runs or is allowed without another approval, or looks like something else | Agents change their instructions often. If every change blocked, people would stop reading the finding that matters |
| `stardome:agents` does not decode hidden text | The report may end up in another agent: decoding it would hand over the message |
| `toml`, only with its reader, for the Codex settings | TOML has too many cases for a reader of our own. It is the usual library in Rust, uses no C, gives the position of each value and limits the depth. It reads the Stardome settings too |
| Our own reader for JSON and for the header of skills | We need the position of each value, to accept comments and to see repeated keys, which other readers keep quiet about. From YAML only what those headers use is read; the rest is listed under "Not reviewed" |
| Agent settings that Git ignores are always shown and, by default, do not block | There is no way to know how long they have been there, and keeping what was already seen would let an agent mark it as seen. [More](#files-ignored-by-git) |
| A mistake in the settings does not stop the review: the default settings or the `recommended` profile are used and the review is incomplete | If it stopped, the change that fixes it could not be reviewed |
| Lowering the settings gives a high finding, which blocks | It affects every later review: a person has to accept it |
| In the exceptions, the last match wins | It is the easiest to explain and to read, as in `.gitignore` |
| Our own engine with the rules of Betterleaks, instead of running its program | There is nothing to download, check or keep updated, and it is faster because no program has to start. In exchange, a new version of the rules has to be imported and compared |
| OSV-Scanner is downloaded on request, and not included | It weighs several times more than Stardome, and whoever does not use the module does not need it |
| Only our own copy of OSV-Scanner is used, and not the one of the system | Its options and messages change between versions, and an unexpected one could look like "no problems" |
| `stardome:dependencies` is not in use until the person downloads what it needs | Otherwise, every change in dependencies would leave the review incomplete for people who never asked for it. It is still said, in `pending`, so that it does not look like "no problems". Once downloaded, or if the settings ask for it, whatever is missing makes the review incomplete |
| The first download is kept whole or not at all | If only some kinds were kept after canceling, the module would be in use and the others would leave the review incomplete |
| A program that downloads cancels by closing the standard input | It works the same on every system, and also if that program closes or fails. Stardome has time to delete what was half done |
| `curl` for downloads, and not a library | Few commands need the internet. Without network code in the program, a review cannot use it by mistake: only `stardome:packages` does, when it is on |
| `stardome:packages` uses `curl` too, and only in that module | It adds no library, and it stays easy to see that the rest of a review does not use the internet |
| `stardome:packages` does not make the review incomplete for private names | It would never be complete in a project that has them. What was not asked is still said |
| Data that is more than 30 days old makes the review incomplete | New vulnerabilities appear every day: with old data, "nothing found" says little |
| `stardome:defenses` and `stardome:environment` compare the whole change, not file by file | Moving code would look like removing a protection in one place and adding a weakness in another |
| Access checks are recognised by the marks of the frameworks and by their name | Understanding what each program does is not possible without running it. A few well-known marks give few false alarms, and [its page](modules/defenses.md#what-stardomedefenses-misses) says what is left out |
| `stardome:defenses` and `stardome:environment` have their own rules | Rules written to review a whole project report what was already there. These need to know what there was before |
| Our own YAML reader for `stardome:environment` | It needs the position of each value and to go on after an odd line, and it limits depth and size. It reads what those files use, without aliases |
| `regex`, `aho-corasick` and `memchr` | They are the usual Rust libraries to search text, and their time grows with the size of the text whatever the pattern: a file cannot block the review |
| `toml_datetime`, for the expiry date | It is the date library that `toml` already uses: it adds nothing new |
| The expiry date uses the clock of the computer, in UTC | The same day counts the same on every computer. The date of a commit is chosen by whoever makes it |
| English for the names, English and Spanish for the messages | A single name for each thing works in any project, and each person reads the explanations in their language |
| Its own repository | Nobody has to have it, and it publishes at its own pace |
| Using existing tools for secrets, dependencies and patterns | They already do it well |

## To be decided
- Whether to go on, depending on the [measurements in real projects](https://github.com/termi7805/stardome/issues/8).
