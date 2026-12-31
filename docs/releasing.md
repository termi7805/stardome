# Publishing a version
A tag that starts with `v` starts [`release.yml`](../.github/workflows/release.yml). It checks the tag, runs the tests and builds on each system, and leaves the release **as a draft**. Nobody else sees it until a person publishes it. Nothing else starts it.

## What it does
1. **`check`**: the tag is the version in `Cargo.toml`, the version has notes, the commit is in `main`, and the [licenses of others](#licenses-of-others) are up to date.
2. **`build`**, on a machine of each system and processor: `scripts/package <version> --test` runs all the tests, builds the executable the same way and tries it with a small project.
3. **`draft`**: gathers the executables, adds the licenses, makes and checks the list of sums, writes the notes with the table of files and creates the draft. If the tag already has a release or a draft, it stops: it never replaces files.

The systems that are released are in one place, `systems` in the job `check`. Now they are Linux, macOS and Windows, each on x86_64 and arm64. If the tests or the build of any of the six fail, there is no draft. A system taken out of that list is tested and built the same, but its executable is not kept and its failures do not stop the release.

The tests on Windows include [`tests/network.rs`](../tests/network.rs), which checks that Stardome connects to no other computer where Git would. The summary of the run has a table with the settings that make Git connect.

## Before
- Change `version` in `Cargo.toml` and run `cargo check`, so that `Cargo.lock` changes too.
- Write the notes in `docs/releases/<version>.md`. The table of files, the commit and how to check the sum are added on their own.
- Run `scripts/licenses` if `Cargo.lock` or the version of Rust has changed.
- Merge it into `main`.

## Rehearsing
A rehearsal goes through the same steps with a version such as `0.1.0-rc.1`, from a branch that is not merged:

```sh
git switch -c rehearsal origin/main
sed -i 's/^version = "0.1.0"$/version = "0.1.0-rc.1"/' Cargo.toml
cargo check
git commit -am "chore: rehearse 0.1.0"
git tag v0.1.0-rc.1
git push origin v0.1.0-rc.1
```

It uses the notes of `0.1.0`. A version with a hyphen does not have to be in `main`, and its draft is marked as a pre-release, so it never becomes the latest one, even if it is published. Look at the draft, download its files and try them.

WSL is tried by hand, because GitHub does not support virtual machines inside its own. On a Windows with WSL, with a project on the Windows disk and another in the WSL one, and `X` for the version:

```sh
cd /mnt/c/Users/<you>/<project>
~/stardome-X-linux-x86_64 check --changes
```

```powershell
cd \\wsl.localhost\<distribution>\home\<you>\<project>
C:\Users\<you>\Downloads\stardome-X-windows-x86_64.exe check --changes
```

Both have to give the same result as `stardome` inside the system where the project is. In the first case, also put a link in the project with `cmd /c mklink link \\127.0.0.9\share\x`, and check with `netstat -n` in Windows that nothing connects to `127.0.0.9`.

Then delete the draft with its tag:

```sh
gh release delete v0.1.0-rc.1 --cleanup-tag --yes
git tag -d v0.1.0-rc.1
```

If something fails, fix it in `main` and rehearse again with `rc.2`.

## Publishing
```sh
git switch main && git pull --ff-only
git tag v0.1.0
git push origin v0.1.0
gh run watch
gh release view v0.1.0
```

Read the notes of the draft, download the files and check the sums. Then:

```sh
gh release edit v0.1.0 --draft=false --latest
```

After the first version, 0.1.0, these texts are no longer true and have to change:

- In the `README.md`: "There is no download yet", in "Try it"; "no version has been published" and that it is only tested on Linux x86_64, in "Good to know before you start"; and "How it will work once there are versions", in the table of the documentation.
- The notice at the start of [`docs/installing.md`](installing.md). If it has been tried in WSL, say so there and in the notes.
- The systems where the tests have been run, in [`docs/design.md`](design.md), and that the defense against network paths has not been tried on a real Windows. With what the table of the run says, tick the rest of [#58](https://github.com/termi7805/stardome/issues/58).

## If something goes wrong
- **A job fails before the draft.** Nothing has been published. If it was the machine, use `gh run rerun <id> --failed`. If it was the code, delete the tag with `git push origin :v0.1.0` and `git tag -d v0.1.0`, fix it in `main` and create it again.
- **The draft is wrong.** Delete it with its tag, as in a rehearsal.
- **It is already published.** Do not replace its files or move its tag: somebody may have downloaded them, and other programs rely on the sums. Publish a new version, such as `0.1.1`. If the bad one is dangerous, hide it with `gh release edit v0.1.0 --draft` and say why in the notes of the new one. If there was an earlier version, make it the latest again with `gh release edit <tag> --latest`.

## Licenses of others
`scripts/licenses` writes `data/licenses.txt`, which `stardome licenses` shows and every release includes. It takes the packages in `Cargo.lock` that go inside the executable of any system, and those of the standard library of Rust. It needs the component `rust-src` of the version in `rust-toolchain.toml`. If a package has no text, or its license is not one of those allowed, it stops.

The texts in `data/licenses/` are those that do not come with a package: Rust, its Unicode tables and musl. When the version of Rust changes, check which version of musl it brings.
