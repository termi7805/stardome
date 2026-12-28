# Writing a module

A module is a program, in any language, that receives the changes and answers with its findings. This is **format 1**; `stardome info` gives it in `moduleFormat`. How to add one to a project and approve it is in the [README](../README.md#your-own-modules).

## An example
`security/review.py`:

```python
import json, sys

change = json.load(sys.stdin)
results = []
for file in change["files"]:
    after = file["after"]
    if not after or after["binary"] or after["link"]:
        continue
    with open(after["file"], encoding="utf-8", errors="replace") as lines:
        for number, line in enumerate(lines, 1):
            if "eval(" in line:
                results.append({
                    "ruleId": "no-eval",
                    "level": "error",
                    "message": {"text": "eval runs any text it is given"},
                    "locations": [{"physicalLocation": {
                        "artifactLocation": {"uri": after["path"]},
                        "region": {"startLine": number},
                    }}],
                    "properties": {"fix": "Read the value with json.loads."},
                })

run = {"tool": {"driver": {"name": "review"}}, "results": results}
print(json.dumps({"version": "2.1.0", "runs": [run]}))
```

## What it receives
One JSON document in the standard input:

```json
{
  "format": 1,
  "module": "company:review",
  "language": "en",
  "scope": "changes",
  "starting": false,
  "files": [
    {
      "before": {"path": "src/a.js", "file": "/change/before/src/a.js", "link": false, "binary": false},
      "after": {"path": "src/a.js", "file": "/change/after/src/a.js", "link": false, "binary": false},
      "lines": [{"before": {"start": 3, "count": 0}, "after": {"start": 3, "count": 2}}]
    }
  ]
}
```

- **`before` and `after`** are `null` if the file did not exist or no longer does. `path` is its name in the project, and `file`, where to read that version. In a link, the content is the place it points to.
- **`lines`** says which lines change. They start at 1.
- **`scope`** is `changes` or `everything`. With `everything`, `before` is always `null`.
- **`starting`** says that this is the state before the change. Stardome calls the module twice, and discounts from the first answer what was already in the second. A module does not have to know what is new. One that compares `before` and `after` on its own should give no results then.
- **`language`** is `en` or `es`, for its messages. It is also in `STARDOME_LANGUAGE`.

New fields can appear at any time and must be ignored. `format` changes only if one is removed or changes its meaning.

## Where it runs
| Place | What it has |
|---|---|
| `/module` | Its own files, and only those. It starts here |
| `/change` | The files under review, before and after |
| `/usr` | The programs installed in the system |
| `/tmp` | An empty folder to write in, up to 256 MiB, that is deleted at the end. It is also its `HOME` |

Everything except `/tmp` is read-only. There is nothing else: no home folder, no rest of the project, no `.git`, no variables of the person and, unless allowed, no network. With `network = true`, it reaches the internet but not this computer or the local network. With a list of sites, [only those](#using-the-network).

| Limit | Value |
|---|---|
| Time | What is left of the review, up to 2 minutes |
| Memory | 1 GiB, with what it writes |
| Processes and threads | 256 |
| Answer | 4 MiB |
| Findings | 1000 |

## Using the network
With `network = ["api.example.com"]` there is no route to anywhere and no DNS. The only way out is a proxy of Stardome in `http://127.0.0.1:3128`, already set in `HTTPS_PROXY` and `HTTP_PROXY` (and in lowercase). Programs that follow them need nothing else:

```python
import urllib.request
urllib.request.urlopen("https://api.example.com/check", data=b"...")
```

```
curl https://api.example.com/check
```

- **A program that ignores those variables does not connect.** Give it the proxy with its own option. It has to use `CONNECT`, as usual for HTTPS.
- **Do not look up the names.** The proxy does it. Inside, no name can be resolved.
- **Only HTTPS, on port 443 and IPv4,** with the name of the site in the connection (SNI), as all usual tools do. A connection that hides it (ECH) is refused.
- **32 connections at once.** The others wait.
- What is refused gets a 403 with the reason, and the review mentions it. If the site cannot be reached, a 502. An attempt that does not go through the proxy fails at once, and the review does not know about it.

The programs that keep the way open count for the [limits](#where-it-runs): one process, and two threads for each connection.

## What it answers
[SARIF 2.1.0](https://docs.oasis-open.org/sarif/sarif/v2.1.0/sarif-v2.1.0.html) in the standard output, and code 0, also when there are findings. Many tools can already write it. From each of `runs[].results[]`, Stardome uses:

| Field | Use |
|---|---|
| `message.text` | What happens. Required |
| `locations[0].physicalLocation.artifactLocation.uri` | The file: its `path`, or its `file`. Required |
| `physicalLocation.region` | `startLine`, `startColumn`, `endLine` and `endColumn`. Without it, or if it does not exist, the whole file |
| `physicalLocation.contextRegion` | The wider range that makes the finding unique, such as the whole test when `region` only marks its check. Optional |
| `ruleId` | The rule, which becomes `company:review/<ruleId>`. Anything other than letters, numbers, `.`, `_` and `-` turns into `-` |
| `level` | `error` is high, `warning` medium and `note` low. Without it, the one of the rule in `tool.driver.rules`, or `warning` |
| `properties.fix` | What to do |
| `properties.side` | `before` if it is about the previous version, such as something removed |
| `properties.was` | `startLine` and `startColumn` of the same finding in the previous version, if its line changed. It only counts if the module found it there too |

Columns count as SARIF says: in UTF-16 units, unless `columnKind` is `unicodeCodePoints`.

**To say that something was not reviewed,** add a notification with `level: "error"` in `invocations[].toolExecutionNotifications`, with its file if it is about one. `executionSuccessful: false` without any means that the module failed. Both leave the review incomplete.

**What Stardome does not take:**
- A finding without a file, or in a file that the module was not given, is not shown and leaves the review incomplete.
- `suppressions` are ignored: a comment in the code under review cannot turn off a finding.
- Any code other than 0, an answer that is not SARIF, or going over a limit: the module fails and the review is incomplete.

## One of ours, with this format
`stardome module <name>` reviews with an official module what comes in the standard input, and answers as described here. It is a complete example, and the tests check that `stardome:traps` gives the same findings this way, isolated, as in a normal review.

A normal review does not use it: it runs the official modules inside Stardome, without starting programs or needing approval.

## Sharing it
A module that others can bring with `stardome add user/module` is a public GitHub repository with a `stardome-module.toml` in its root:

```toml
command = "python3 review.py"
network = ["api.example.com"]
```

`network` is optional. `stardome add` copies it to `stardome.toml`, where the person can narrow it before approving.

The whole repository is its `/module`, up to 2000 files and 64 MiB, without links or submodules.
