# Installing
On Linux, WSL and macOS:

```sh
curl -fsSL https://raw.githubusercontent.com/termi7805/stardome/main/install.sh | sh
```

On Windows, in PowerShell:

```powershell
irm https://raw.githubusercontent.com/termi7805/stardome/main/install.ps1 | iex
```

They take the latest version or, while there is none, the newest test version. `STARDOME_VERSION` chooses another: `… | STARDOME_VERSION=0.1.0-rc.1 sh`, or `$env:STARDOME_VERSION = "0.1.0-rc.1"` before the Windows line. They check the SHA-256 and put the program in the same place as the steps below, which do the same by hand. The Windows one also adds the folder to your `Path`.

## By hand
Each version is published in the [releases of this repository](https://github.com/termi7805/stardome/releases), with one executable per system and no installer. You also need Git.

| System | Processor | File |
|---|---|---|
| Linux, also inside WSL | x86_64 | `stardome-<version>-linux-x86_64` |
| Linux, also inside WSL | arm64 | `stardome-<version>-linux-aarch64` |
| macOS | Apple silicon | `stardome-<version>-macos-aarch64` |
| macOS | Intel | `stardome-<version>-macos-x86_64` |
| Windows | x86_64 | `stardome-<version>-windows-x86_64.exe` |
| Windows | arm64 | `stardome-<version>-windows-aarch64.exe` |
| All | | `stardome-<version>-LICENSES.txt` |
| All | | `stardome-<version>-SHA256SUMS` |

The address is always the same, with a `v` before the version in the folder but not in the file:

```
https://github.com/termi7805/stardome/releases/download/v<version>/<file>
```

These names do not change between versions, so that other programs can rely on them. `SHA256SUMS` has one line for each of the other files: the SHA-256 sum, two spaces and the file name. A system that is not in that list has no executable in that version.

The executables are not signed. The sum tells you that the file arrived whole and is the one in the release, not who made it. The Linux ones do not depend on the libraries of the system, so they also work in old distributions and in those of WSL, whatever their version.

## Linux
Inside WSL it is the same, with the Linux file. In these commands, `X.Y.Z` stands for the version you choose.

```
version=X.Y.Z
file=stardome-$version-linux-$(uname -m)
from=https://github.com/termi7805/stardome/releases/download/v$version
curl -fLO "$from/$file" -O "$from/stardome-$version-SHA256SUMS"
sha256sum --check --ignore-missing "stardome-$version-SHA256SUMS" &&
    install -D -m 755 "$file" ~/.local/bin/stardome
```

`~/.local/bin` has to be in your `PATH`.

## macOS
```
version=X.Y.Z
file=stardome-$version-macos-$(uname -m | sed s/arm64/aarch64/)
from=https://github.com/termi7805/stardome/releases/download/v$version
curl -fLO "$from/$file" -O "$from/stardome-$version-SHA256SUMS"
grep " $file\$" "stardome-$version-SHA256SUMS" | shasum -a 256 --check &&
    mkdir -p ~/.local/bin && install -m 755 "$file" ~/.local/bin/stardome
```

`~/.local/bin` has to be in your `PATH`. If you download it with a browser instead, macOS blocks it because it is not signed. Once you have checked the sum, allow it with `xattr -d com.apple.quarantine <file>`.

## Windows
In PowerShell. On an arm64 processor, change `x86_64` to `aarch64`:

```
$version = "X.Y.Z"
$file = "stardome-$version-windows-x86_64.exe"
$from = "https://github.com/termi7805/stardome/releases/download/v$version"
Invoke-WebRequest "$from/$file" -OutFile $file
Invoke-WebRequest "$from/stardome-$version-SHA256SUMS" -OutFile SHA256SUMS
$sum = (Get-FileHash $file).Hash
if (Select-String -Quiet -SimpleMatch "$sum  $file" SHA256SUMS) {
    $folder = "$env:LOCALAPPDATA\Programs\Stardome"
    New-Item -ItemType Directory -Force $folder | Out-Null
    Move-Item -Force $file "$folder\stardome.exe"
} else { "The sum does not match" }
```

Add that folder to your `Path`. Windows may warn that it does not know the program, because it is not signed.

## Updating, going back and removing
To update or to go back, put the executable of the other version in the same place. Your `stardome.toml` files and dismissals are in your projects, and your default settings and [history](history.md) in your own folders, not next to the program, and installing does not touch them. To remove it, delete the executable.

## Building
You need Rust 1.100 or later to build it, and Git to use it.

```
cargo build --release
```

The program ends up in `target/release/stardome`, or `target\release\stardome.exe` on Windows.

### Preparing a release
```
scripts/package 0.1.0
```

It needs Python 3.11 or later. It builds the executable of the computer where it runs, checks that the version is the one in `Cargo.toml`, tries it with a small project, and leaves the executable and the list of sums in `dist/` with the names of [Installing](#installing). It publishes nothing and creates no tags.

On Linux it needs the Rust target `x86_64-unknown-linux-musl` or `aarch64-unknown-linux-musl`. With `--target` it builds for another one, if its Rust target and linker are there. To put together what several computers have built, gather the executables in `dist/` and run `scripts/package 0.1.0 --sums`, which makes the list again.

With `--test` it also runs all the tests first. How a version is published is in [Publishing a version](releasing.md).
