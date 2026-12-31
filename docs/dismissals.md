# Dismissals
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

## When it applies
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

## What is not saved
- **Nothing that Git does not already have.** The fingerprint of a short password lets someone check whether they guessed it. That is why `ignore` requires the file to be in a commit: whoever can see the fingerprint can already see the line. If you later erase the secret from the history, erase the dismissal too.
- **In files that Git ignores** there is no commit. If the finding masks part of its text, it is not saved; a password that Stardome does not recognise would leave its fingerprint.
- **A reason that repeats the secret** of the finding is rejected, if it appears as is.

## What dismissals miss
- A dismissal covers the reported lines and, for swallowed errors and CI steps, what surrounds them. It does not cover what those lines use: if a hook runs `review.sh`, a change in that program does not invalidate it.
- When a file has several identical findings, they are told apart by their order: if one is removed and an identical one is added, it may be taken for the same.
- If two branches change the same spot of the file, Git asks you to resolve the conflict: just keep both entries.
- The clock of the computer may be wrong, or be changed by whoever administers it.
