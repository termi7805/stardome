# The `stardome:dependencies` module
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

## Getting it ready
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

The [settings](../settings.md) of the project can ask for more or less:
- `"stardome:dependencies" = "off"` turns it off, and nothing is said about it.
- `"block"` or `"warn"` ask for it, unless they are in your [default settings](../settings.md#default-settings): without the download, a change in dependencies leaves the review incomplete.

### From another program
`stardome tools`, in the folder of the project, says in JSON what there is:

- **`ready`**: whether the first download has been made. **`data`** has the date, `size` and age in `days` of each kind, whether it is `old`, and whether it is `ready` or damaged.
- **`needed`**: the kinds of dependencies in the project, or `null` outside a repository. **`missing`**: the ones that are not there or are damaged.
- **`install`** and **`update`**: about how many bytes it takes to download what is missing, or everything again. `null` if this system cannot use it. **`size`** is what it takes up now.
- **`from`**: where it is downloaded from.

`stardome download --format json` gives one line of JSON per event: `plan`, with the exact sizes; `progress`, with the bytes `done` out of `total` and `what` is being downloaded; and at the end `done` or `error`. An error has a `text` for the person and a `kind`: `connection`, `disk`, `changed`, `system`, `stopped` or `other`. To cancel, close its standard input, which must stay open until then: it cleans up and stops.

## What `stardome:dependencies` reads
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

## What `stardome:dependencies` misses
- Vulnerabilities that are not in OSV, or that were added after your data was downloaded.
- Whether your program uses the vulnerable part.
- Vulnerabilities of the language itself, of system packages and of container images.
- Packages that do not come from the usual registry: a Git address, a private one with the same names, or code copied into the project.
- A new vulnerability in a version you already had. To see those, review the whole project with `stardome check`.
- Whether a `package-lock.json` tells the truth: what it says is what is reviewed.
- Kinds of dependency files that are not in any of these lists.
