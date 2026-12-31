# Using Stardome from another program
## The short result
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
- **`name`** says the rule in a few words. For [your own rules](own-rules.md) it comes from their `id`. It is `null` for rules of other modules.
- **`line`**, **`column`**, **`endLine`** and **`endColumn`** mark the fragment. They start at 1, columns count characters and `endColumn` is the one after the last. They are `null` if the finding is about the whole file. With `removed`, they are the ones it had before the change.
- **`notes`** says what could not be reviewed.
- **`remarks`** says other things worth knowing, such as the date of the vulnerability data. They do not change the result.
- **`pending`** says what is not reviewed because [a download is missing](modules/dependencies.md#getting-it-ready): `module`, `title` and `text`, the `kinds` of dependencies, the approximate `size` in bytes (`null` if this system cannot use it) and `from` where. It is not a finding, and does not change the verdict: whoever shows the result should say it.
- **`approvals`** has the names of [your own modules](own-modules.md) that wait for an approval. The review is incomplete without them.
- **Limits:** up to 100 findings, 2000 places among all of them, with at least 20 for each finding, and 20 notes. `more…` counts the rest. Each text has up to 1000 characters.
- **Compatibility:** `format` changes only if a field is removed or changes its meaning. New fields can appear at any time and must be ignored. `stardome info` gives the format in `summaryFormat` without reviewing anything.

## Settings and dismissals
**To manage a project,** `stardome settings` gives the settings and dismissals of the folder in one line of JSON. `applied` says whether the base branch already has them, which is when they count. `stardome set` changes `profile`, `ignored_settings` or a module, and `default` leaves it without a value of its own, or all of them with `stardome set all default`. It refuses to touch a file with mistakes. `stardome restore` takes the `finding` of a dismissal, and `--file` if it is in several files.

With `--default`, both work on your [default settings](settings.md#default-settings) from any folder, and the JSON has the same shape. `scope` says which of the two it is. Each value says where it comes from, in `profileFrom`, `ignoredSettingsFrom` and the `from` of each module: `project`, `default` or `builtin`. `followed` is the value it would have without one of its own, and `default` says which file has your default settings and whether it has mistakes. `defaultSettings` in `stardome info` says that this version knows about them.

## Your own rules and modules
If the project has [its own rules](own-rules.md), `modules` has one more, `rules`, that is set like the others. `ownRules` in `stardome info` says that this version knows about them.

If it has [its own modules](own-modules.md), they are in `modules` like the others, and `ownModules` says the `state` of each one: `approved`, `pending`, `changed`, `missing` (it has to be brought from Git) or `unusable`, with a `text` that explains it. `inBase` says whether it is about the version in the base branch or the one in the folder. In the short result, `approvals` has the names of those that wait for an approval. `stardome approve <module> --format json` gives everything to show the person, with a `code`; `--confirm <code>` approves exactly that. In it, `network` is `true` if the module has any network, and `sites` is its list of sites, or `null` if there is none: with `network` in `true`, that means the whole internet. `ownModules` in `stardome info` says that this version has them.

**To create and change them,** there are orders that edit `stardome.toml` and keep its comments, its order and everything else. `ownEditing` in `stardome info` says that this version has them. With `--format json`, each one answers with one line.

| Order | What it does |
|---|---|
| `stardome rules` | The `rules` with their settings, a `state` and a `trial` with their examples. `state` is `applied`, `pending` (not in the base branch yet), `changed` (it is there in another way) or `removed` (it is still there). `quiet` and `loud` are the numbers of the examples in `bad` and `good` that fail |
| `stardome rules put [id]` | Saves the rule of the input, with the names of [its settings](own-rules.md). Without `id` it is a new one, and its name comes from the message if it has none. What is not sent is removed |
| `stardome rules try` | Tries the rule of the input and saves nothing. `mistakes` says what is wrong with it, `trial` whether it reports each example, and `project` where it matches now. With `"when": "removed"`, where the text is now. It takes 10 seconds at most, and `slow` says that there was no time for everything |
| `stardome modules` | The same list as `stardome approve` |
| `stardome modules put [module]` | Saves `name`, `command`, `files`, `in` and `network`. In one from Git, only `in` and `network` |
| `stardome rules remove`, `stardome modules remove` | Remove one, with the comment above it. An approval stays: `stardome revoke` withdraws it |

- **None of them runs or approves anything.** As with any change in the settings, they count once they reach the base branch, and [the review reports them](settings.md#which-settings-are-used).
- **They leave the file alone** if it has mistakes, if it would end up with them, or if it is a link. The lists give a `stamp` of the file: with `--expect <stamp>`, it is not touched if it is no longer the same.
- **The input** is an object of at most 64 KiB.
- **The texts of a rule and the `content` of a file come as they are written,** so that they can be edited and checked. Clean them before showing them.

In the list of modules, each one says its `command`, `files`, `in`, `network` and `sites`, or `from` and `commit`. `lastApproval` is the day it was last approved, `changed` the files that changed since then, and `changedParts` what else: `source`, `command`, `program`, `network`, `in` or `files`. It is `null` if it is not known. `inFolder` says whether `stardome.toml` has it now.

To show the code before approving it, `stardome approve <module> --show <file> --code <code>` gives one of the `files` of the offer, as it is approved. If something changed, it fails and has to be looked at again from the start. `binary` says that it is not text, and `cut` that only the first 512 KiB are there.

## What a fix has solved
**To know what a fix has solved,** save the result and give it to the next review of the same change, with the same `--base`: `stardome check --changes --base <ref> --format summary --earlier <file>`. `earlierResult` in `stardome info` says that this version knows how. The result then says more:

- **In each place, `earlier`** says whether that finding was already there. An edited line that still has the same problem counts as the same finding.
- **`earlier.gone`** has what Stardome no longer finds. It is not a proof that it is fixed.
- **`earlier.unclear`** has what no longer shows up without being solved, with a code in `why` and a text in `reason`: it could not be reviewed (`notReviewed`), its rule is off (`off`), it was dismissed (`dismissed`), it was already in the base (`alreadyThere`), Git ignores the file now (`ignored`), the file of the test was deleted (`noFile`), the comparison is with another commit (`otherBase`), or the same file has a new finding of a silenced warning or a removed or weaker test or check (`dodged`).
- **`earlier.partial`** says that the earlier result did not have everything, so some findings may look new without being so.

Each one in `gone` and `unclear` has `id`, `rule`, `name`, `severity`, `path`, `line` and `removed`, as they were. A test that was new in the change and is deleted from a file that stays counts as gone: nothing says that it existed.

## History
**For the history,** add `--agent` and `--model` to `stardome check --changes` to say who made the change. They can always be sent: with the [history](history.md) off, nothing is kept. `stardome history --format json` and `stardome guidelines --format json` give one line of JSON, [described in its page](history.md#from-another-program). `historyFormat` in `stardome info` says that this version has them.

## Exit codes
Exit codes are [the same](usage.md#exit-codes). With code 2 there is no result: the reason goes to standard error.
