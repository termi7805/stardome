# The `stardome:packages` module
Looks at the packages that a change adds and reports the ones that do not exist, are very recent or have a name almost equal to a well-known one. An agent can make up the name of a package, and someone else can register it.

**It is off until you turn it on,** because it asks the public registries over the internet:

```
stardome set stardome:packages block --default
```

That goes in your [default settings](../settings.md#default-settings). **A project cannot turn it on:** if its `stardome.toml` asks for it and you have not, nothing is sent and the review is incomplete, saying why. Once it is on, a project can set it to `"warn"` or `"off"`.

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

## What it sends
One request for each new name, with the name and nothing else: no version, no file, no project and no identifier of yours. If a registry answers that a name does not exist (404), it gets one more request in that review, for a package that is known to exist: `isarray` in npm, `six` in PyPI, `cfg-if` in crates.io or `psr/log` in Packagist. That tells a missing package from a network that answers 404 to everything. The registry sees your address, as when you install a package, and that the request comes from `stardome`.

| Dependencies | Files | Asked to |
|---|---|---|
| npm | `package.json` | `registry.npmjs.org` |
| PyPI | `pyproject.toml`, `Pipfile`, `requirements*.txt`, `requirements*.in` | `pypi.org` |
| crates.io | `Cargo.toml` | `index.crates.io` |
| Packagist | `composer.json` | `repo.packagist.org` |

- **The project cannot choose the server.** They are always those four, over HTTPS and without following redirections.
- **Apart from that check, well-known packages are not asked about,** such as `react` or `requests`. Their names come in `data/known-packages.toml`.
- **Nothing is saved.** Each review asks again, up to 200 names. The result says how many were looked up and where.

It needs `curl`, and uses the proxy of your system, if there is one.

## What it never sends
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

## What lockfiles say
Another registry can be named only in a lockfile. `package-lock.json` (any version), `npm-shrinkwrap.json`, `yarn.lock`, `pnpm-lock.yaml`, `bun.lock`, `uv.lock`, `poetry.lock`, `pdm.lock`, `pylock.toml`, `Pipfile.lock`, `Cargo.lock` and `composer.lock` are read for that, both as they are and as they were before the change.

- **A package from another registry** closes its whole kind. If it is of an npm scope that already has its own registry in `.npmrc`, only that scope.
- **A package from Git, a folder or an address of its own** closes nothing else: only that name is not sent.
- **A lockfile that cannot be read** closes its kind: one that is broken, over 32 MiB or with a merge conflict, and always `bun.lockb`, which is not text. The same happens if the one from before the change cannot be read, for example because it is over 10 MiB.
- **A lockfile that the change touches can only close.** It never makes Stardome ask for more, and it never chooses the server.

Similar names are looked for on your computer, so they are also reported for packages that are not sent because of the registry or the scope.

## What `stardome:packages` misses
- **A private registry that is not in those files,** such as one that is only set in CI or in a `Dockerfile`, or a lockfile that does not say it: `pnpm-lock.yaml` and the `yarn.lock` of Yarn 2 or later usually leave it out. A name without a scope would be sent, and reported as nonexistent. Say in the project which registry it comes from.
- **Private packages of a submodule,** if they are asked for only by their name.
- **When a package of Packagist appeared, if it has no stable version.** It counts as existing, and its age is not known.
- Go, Maven, NuGet, RubyGems and the other kinds, and what is written in `setup.py`. The result says which files were not looked at.
- The packages that your dependencies bring, and a lockfile that changes on its own.
- Whether the version exists, and very recent versions of a package that already existed.
- Whether a package is harmful: an old one with a different name can be. For the known ones, use [`stardome:dependencies`](../modules/dependencies.md).
- Names that imitate a package that is not in the list, or that add a word to it, such as `react-official`.
