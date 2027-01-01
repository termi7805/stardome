#!/bin/sh
# Installs or updates Stardome on Linux, WSL and macOS, in ~/.local/bin:
#
#   curl -fsSL https://raw.githubusercontent.com/termi7805/stardome/main/install.sh | sh
#
# It downloads the executable of this computer from the releases of GitHub, checks its SHA-256 and
# puts it there. STARDOME_VERSION chooses a version, such as 0.1.0-rc.1. Without it, the latest one
# or, if there is none yet, the newest test version.
set -eu

repo=termi7805/stardome
web=https://github.com/$repo/releases

fail() {
    echo "stardome: $1" >&2
    exit 1
}

fetch() {
    curl --proto '=https' --tlsv1.2 -fL "$@"
}

find_tag() {
    if [ -n "${STARDOME_VERSION:-}" ]; then
        echo "v${STARDOME_VERSION#v}"
        return
    fi
    place=$(fetch -sS -o /dev/null -w '%{url_effective}' "$web/latest") || return 1
    case $place in
        */tag/v*) echo "${place##*/}" ;;
        *)
            # The list also has tags without files.
            tags=$(fetch -sS "$web.atom" | sed -n 's|.*/releases/tag/\(v[^"]*\)".*|\1|p') || return 1
            for tag in $tags; do
                if fetch -sI -o /dev/null "$web/download/$tag/stardome-${tag#v}-SHA256SUMS"; then
                    echo "$tag"
                    return
                fi
            done
            ;;
    esac
}

sum_of() {
    if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d ' ' -f 1
}

main() {
    command -v curl >/dev/null || fail "curl is needed"
    case $(uname -m) in
        x86_64) machine=x86_64 ;;
        arm64 | aarch64) machine=aarch64 ;;
        *) fail "there is no executable for $(uname -m)" ;;
    esac
    case $(uname -s) in
        Linux) system=linux ;;
        Darwin) system=macos ;;
        *) fail "there is no executable for $(uname -s)" ;;
    esac

    tag=$(find_tag) || fail "GitHub does not answer. Try again later"
    echo "$tag" | grep -Eqx 'v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?' || fail "no version was found"
    version=${tag#v}
    file=stardome-$version-$system-$machine

    folder=$HOME/.local/bin
    mkdir -p "$folder"
    work=$(mktemp -d "$folder/.stardome-XXXXXX")
    trap 'rm -rf "$work"' EXIT
    trap 'exit 1' HUP INT TERM
    fetch -sS -o "$work/sums" "$web/download/$tag/stardome-$version-SHA256SUMS" ||
        fail "version $version was not found"
    sum=$(sed -n "s/^\([0-9a-f]\{64\}\)  $file\$/\1/p" "$work/sums")
    [ -n "$sum" ] || fail "version $version has no executable for this computer"
    echo "Downloading Stardome $version"
    fetch --progress-bar -o "$work/$file" "$web/download/$tag/$file"
    [ "$(sum_of "$work/$file")" = "$sum" ] || fail "the SHA-256 of $file does not match. Nothing was installed"
    chmod 755 "$work/$file"
    mv -f "$work/$file" "$folder/stardome"

    echo "Stardome $version is in $folder/stardome"
    command -v git >/dev/null || echo "It also needs Git, which is not installed."
    case :$PATH: in
        *":$folder:"*) echo "In a Git project with changes, run: stardome check --changes" ;;
        *) echo "Add $folder to your PATH to run it as: stardome" ;;
    esac
}

main
