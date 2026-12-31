# Your own rules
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

Their findings are like the rest: they have an `id` for [dismissals](dismissals.md), and follow the profile. `rules = "warn"` in `[modules]` changes all of them, and an exception with `rule = "rules/no-http"`, only that one:

```toml
[[exceptions]]
rule = "rules/no-http"
in = "src/fixtures/**"
action = "off"
```

As with the rest of the settings, [the rules of the base branch count](settings.md#which-settings-are-used). A new rule starts to work once it is there. Until then, `stardome test` is the way to try it. A dismissal stops counting if its rule starts to look for something else.

## Trying them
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

[`stardome rules try`](json.md) tries one that is not saved, and says where it matches in the project.

## What your own rules miss
- They look for text and do not understand code: a comment counts too. With `removed`, a line that is commented out still has the text if the pattern allows it.
- With `removed`, an identical line added in another file of the change counts as the same one moved.
- With `missing`, binary files and links are skipped.
- `stardome.toml` itself is never looked at, because it has the texts of the rules.
- Up to 100 rules, 1000 matches of each one per file and 20,000 in total. Beyond that, the review is incomplete.
