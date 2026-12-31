# Usage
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
stardome licenses                       shows the license of Stardome and the notices of what it includes from others
```

The result goes to standard output; progress and errors go to standard error. Messages are in English or Spanish, depending on the system language. The names of modules, rules and settings are always in English.

## An example
An agent was asked to fix the payments of a shop. This is the change it made:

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

And this is everything that `stardome check --changes` says, with the long lines wrapped to fit here:

```
Changes since main (common point 028e9e4022): 2 files.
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

## What counts as a change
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

## Settings that Git ignores
The permissions you grant to an agent over time usually end up in an ignored file, such as `.claude/settings.local.json`. Stardome reviews those files too, both with `--changes` and in the whole project. Since Git does not keep their previous version, there is no way to know when each thing was added:

- **Normally,** everything in them is shown in every review, in a section of its own, and **does not block**. What you have already checked can be [dismissed](dismissals.md). High findings are always listed in full. A project can [make the rest block](settings.md#block-what-nobody-has-accepted).
- **If the file is ignored since this change** (because a `.gitignore` changes, or because Git used to track it), it counts as new and can block. If Git has a previous version, it is compared with that one.

In SARIF, these findings carry `ignored: true` in `properties`, and the message explains it.

Stardome looks for the files of the [`stardome:agents`](modules/agent-settings.md) module in the project folders that are not ignored, and inside agent folders even if they are, up to 100,000 files. If the limit is reached, it is listed under "Not reviewed".

## Exit codes
| Code | Result |
|---|---|
| 0 | No findings, or findings that do not block |
| 1 | Findings that block, even if the review is incomplete. In `stardome test`, rules that fail |
| 2 | It could not start or write the result |
| 3 | Incomplete review |

To tell the two cases of 0 apart, SARIF has `clean`, `warnings`, `blocking` or `incomplete` in `runs[0].properties.verdict`. Separately, `complete` says whether everything was reviewed, `configuration` which settings were used, and `dismissals` which dismissals were applied.

## What it does not review
Whatever could not be reviewed is shown in the result and makes the review incomplete: files over 10 MiB, anything beyond 256 MiB in total, unreadable files, submodules and other repositories inside the project.

It does not look at intermediate commits: something added and removed in the same branch is not seen, even though it is still in the history.
