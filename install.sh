#!/bin/sh
# Installs telltop from the latest release, without root:
#
#   curl -fsSL https://raw.githubusercontent.com/victornoleto/telltop/main/install.sh | sh
#
# TELLTOP_VERSION   a version such as v0.1.0, instead of the latest
# TELLTOP_BIN       where to put it, instead of ~/.local/bin
set -eu

fail() {
    echo "telltop: $1" >&2
    exit 1
}

fetch() {
    if command -v curl >/dev/null; then
        curl -fsSL "$1" -o "$2"
    elif command -v wget >/dev/null; then
        wget -qO "$2" "$1"
    else
        fail "this needs curl or wget"
    fi || fail "could not download $1"
}

# In a function that runs on the last line, so that a download cut in the middle does nothing.
main() {
    [ "$(uname -s)" = Linux ] || fail "it only works on Linux"
    case $(uname -m) in
        x86_64 | amd64) arch=x86_64 ;;
        aarch64 | arm64) arch=aarch64 ;;
        *) fail "there is no binary for $(uname -m). With Rust: cargo install --locked --git https://github.com/victornoleto/telltop" ;;
    esac
    releases=${TELLTOP_RELEASES:-https://github.com/victornoleto/telltop/releases}
    if [ -n "${TELLTOP_VERSION:-}" ]; then
        from=$releases/download/$TELLTOP_VERSION
    else
        from=$releases/latest/download
    fi
    file=telltop-linux-$arch.tar.gz

    dir=$(mktemp -d)
    trap 'rm -rf "$dir"' EXIT
    fetch "$from/$file" "$dir/$file"
    fetch "$from/SHA256SUMS" "$dir/SHA256SUMS"
    (cd "$dir" && grep " $file\$" SHA256SUMS | sha256sum -c - >/dev/null 2>&1) || fail "the download is damaged, try again"
    tar -xzf "$dir/$file" -C "$dir" telltop

    bin=${TELLTOP_BIN:-$HOME/.local/bin}
    mkdir -p "$bin"
    # Renamed into place, because a running telltop cannot be written over.
    cp "$dir/telltop" "$bin/.telltop.new"
    chmod 755 "$bin/.telltop.new"
    mv "$bin/.telltop.new" "$bin/telltop"

    echo "Installed $("$bin/telltop" --version) in $bin"
    found=$(command -v telltop || true)
    if [ -z "$found" ]; then
        echo "That folder is not in your PATH. Add this line to your shell's start-up file and open a new terminal:"
        echo "  export PATH=\"$bin:\$PATH\""
    elif [ "$found" != "$bin/telltop" ]; then
        echo "Note: another telltop comes first in your PATH: $found"
    else
        echo "Start it with: telltop"
    fi
}

main
