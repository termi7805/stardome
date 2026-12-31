# The `stardome:traps` module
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

## What `stardome:traps` reads
- **Code:** Rust, TypeScript, JavaScript, Python and Go. In Go, tests are the functions `Test…` and `Fuzz…` of `_test.go` files and the methods of a suite. Their checks are `t.Error`, `t.Fatal` and similar, those of testify and Gomega, and functions named `assert…`, `check…`, `require…` and similar.
- **Verification:** GitHub Actions, GitLab, CircleCI and Travis workflows, shell scripts, Makefile, justfile, hooks, and the settings of the tools above.

The rest is counted in two ways:
- **Code in another language** (Java, C#, Vue…) and files that could not be read in full are listed under "Not reviewed" and make the review incomplete.
- **Documents, data, images and styles** do not belong to the module. They are counted by type next to its name, and one by one in SARIF (`notItsOwn`), but they do not make the review incomplete. An unknown file type also goes here.

## What `stardome:traps` misses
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
