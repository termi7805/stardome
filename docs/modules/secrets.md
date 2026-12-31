# The `stardome:secrets` module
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

## Where the rules come from
The rules, and the words to tell a key from normal text, come inside the program: nothing is downloaded or installed, and no other program is run. The search is our own code, made to find the same as Betterleaks 2.0.3. [More about it](../design.md#how-secrets-are-looked-for).

| What | From | License |
|---|---|---|
| The rules, their filters and their test cases | [Betterleaks](https://github.com/betterleaks/betterleaks) 2.0.3 | [MIT](../../data/LICENSE-betterleaks), © 2026 Zachary Rice |
| The `cl100k_base` token table | [tiktoken](https://github.com/openai/tiktoken) | [MIT](../../data/LICENSE-tiktoken), © 2022 OpenAI, Shantanu Jain |

`stardome licenses` shows both notices, after the license of Stardome.

## What `stardome:secrets` misses
- A secret split into pieces, encrypted, or without a telling shape or name.
- A secret written as if it were a hash of a lock file.
- What is inside a compressed file, which is listed as not belonging to the module.
- UTF-16 text, which is listed under "Not reviewed".
- A secret in the name of a file: it is neither looked for nor masked.
- Files that Git ignores, as `.env` usually is.

The `id` of a finding comes from the text of its line, like the fingerprint of a [dismissal](../dismissals.md). It does not reveal the secret, but it does let someone check whether a short password is the right one: keep that in mind before publishing a result.
