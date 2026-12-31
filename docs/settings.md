# Settings
`stardome init` creates `stardome.toml` in the root of the project. Whatever that file does not set follows your [default settings](#default-settings) and, without them, the `recommended` profile.

```toml
profile = "recommended"

[modules]
"stardome:traps" = "warn"

[[exceptions]]
in = "examples/**"
rule = "stardome:traps/swallowed-error"
action = "off"
```

| Profile | What blocks |
|---|---|
| `basic` | High findings of `stardome:secrets` and `stardome:agents`. The other modules only warn |
| `recommended` | High findings of every module |
| `strict` | High and medium findings of every module |

In `[modules]`, each module can override the profile with `"block"`, `"warn"` or `"off"`. The name of the module goes in quotes, because it contains a colon. The `stardome:` prefix is reserved for the official modules.

**Exceptions.** Each `[[exceptions]]` has an `action`, with those same values, and at least `in` or `rule`:
- `in`: a folder or file, from the root and with `/`. `*` stands for any text within a name, and `**` for any number of folders.
- `rule`: a rule, such as `stardome:traps/swallowed-error`. With `"block"`, it blocks at any severity.
- `module`: instead of `rule`, a whole module inside `in`. With neither of them, the exception applies to every module.

If several match, the last one wins. The result says how many findings were turned off.

## Block what nobody has accepted
```toml
ignored_settings = "block"
```

With this, agent permissions [in files that Git ignores](usage.md#settings-that-git-ignores) block too, with the severity that the profile asks for, until someone [dismisses them](dismissals.md) or removes them. An expired dismissal blocks again. It goes at the top of the file, before `[modules]`.

Without this, it is `"warn"`: they are shown and do not block. Think about it before turning it on in a team, because each person has their own file and all of them have to be accepted in the base branch. A permission that seems to hold a key [cannot be dismissed](dismissals.md#what-is-not-saved): it has to be removed from the file.

## Default settings
They are yours, for all your projects on this computer:

```
stardome set profile strict --default
stardome set stardome:traps warn --default
```

For each setting, the first of these that has a value is used:

1. The `stardome.toml` of the project.
2. Your default settings.
3. The usual value: `recommended`, `ignored_settings = "warn"` and each module as the profile says.

A project that sets one thing follows your default settings in the rest, also when you change them later. `stardome set <setting> default`, in the project, goes back to following them.

| System | File |
|---|---|
| Linux | `~/.config/stardome/settings.toml`, or the one in `$XDG_CONFIG_HOME` |
| macOS | `~/Library/Application Support/stardome/settings.toml` |
| Windows | `%APPDATA%\stardome\settings.toml` |

- **They have a profile, `ignored_settings` and modules.** Exceptions, dismissals and your own rules only make sense in each project.
- **They only count on your computer.** Another person, or a server, does not have them. What the whole team needs goes in `stardome.toml`.
- **Asking for less is said in every review:** if your default settings ask for less than usual, and if a project asks for less than them.
- **With mistakes, they are not used** and every review is incomplete until they are fixed.
- **They are the only place that turns on [`stardome:packages`](modules/packages.md),** because it uses the internet.
- **`stardome:dependencies` still waits** for its first download. Your default settings only say what to do with it afterwards.

## Which settings are used
**The ones in the base branch**, in its latest commit, on top of your [default settings](#default-settings). That way, whoever makes the change cannot relax their own review. The result always says which settings were used.

Creating, editing or deleting `stardome.toml` gives a finding that cannot be turned off:

| Rule | What it reports | Severity |
|---|---|---|
| `configuration/lowered` | The change may turn findings off or stop them from blocking, compared with what was there or with your default settings. Removing or weakening one of [your own rules](own-rules.md) counts too | High |
| `configuration/invalid` | The change leaves the file with mistakes, or it is a link | High |
| `configuration/changed` | The change does not lower anything | Low |

`stardome check`, without `--changes`, also uses the settings of the base branch. If the ones in your folder are different, it says so and does not use them. It only uses those in your folder when there is no clear base branch, and it says that too.

## Mistakes
If the settings in the base branch have a mistake, none of them are used: the review runs with your default settings or the `recommended` profile, each mistake is explained with its line, and the review is incomplete. It is also incomplete if the settings ask for a module that this version does not have yet, or turn every module off.

The file must be UTF-8 text of at most 64 KiB, and it cannot be a link.

## What it misses
- A change that moves code to a folder with an exception takes it out of the review, as the exception asks.
- Your default settings are outside the project: a change in them is not a finding. The result says which of their values are used.
- `configuration/lowered` is cautious: it reports a new exception that does not block even if in practice it lowers nothing.
