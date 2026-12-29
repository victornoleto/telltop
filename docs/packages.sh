#!/bin/sh
# Makes the packages of a version, for the architecture of this machine: .deb, .rpm and the one of Arch Linux.
#
#   docs/packages.sh target/x86_64-unknown-linux-musl/release/telltop out
set -eu
binary=$(realpath "$1")
out=$(realpath "$2")
cd "$(dirname "$0")/.."

nfpm=2.49.2
case $(uname -m) in
    x86_64) arch=amd64 from=x86_64 sum=494554fc9105c0bcea5c5e8e6cb9b4ac155ff5b22f27501c9e9e8d8803ca1c15 ;;
    aarch64) arch=arm64 from=arm64 sum=c8fbda66464c76d0dff238ac6edbca5d818c14b333a10611f7dd9a492b7cefde ;;
    *) echo "there is no nFPM for $(uname -m) here" >&2 && exit 1 ;;
esac
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
curl -fsSL "https://github.com/goreleaser/nfpm/releases/download/v$nfpm/nfpm_${nfpm}_Linux_$from.tar.gz" -o "$dir/nfpm.tar.gz"
echo "$sum  $dir/nfpm.tar.gz" | sha256sum -c - >/dev/null
tar -xzf "$dir/nfpm.tar.gz" -C "$dir" nfpm

# Nothing to depend on, because the binary is static.
cat >"$dir/nfpm.yaml" <<YAML
name: telltop
arch: $arch
version: $("$binary" --version | cut -d ' ' -f 2)
section: utils
maintainer: Victor Noleto <victornoleto@users.noreply.github.com>
description: A system monitor that says what your programs are, in plain language
homepage: https://github.com/victornoleto/telltop
license: MIT
# Otherwise it is the name of this machine.
rpm: { buildhost: localhost }
contents:
  - { src: "$binary", dst: /usr/bin/telltop, file_info: { mode: 0755 } }
  - { src: LICENSE, dst: /usr/share/doc/telltop/copyright, file_info: { mode: 0644 }, packager: deb }
  - { dst: /usr/share/licenses/telltop, type: dir, packager: rpm }
  - { src: LICENSE, dst: /usr/share/licenses/telltop/LICENSE, file_info: { mode: 0644 }, packager: rpm }
  - { src: LICENSE, dst: /usr/share/licenses/telltop/LICENSE, file_info: { mode: 0644 }, packager: archlinux }
YAML
for kind in deb rpm archlinux; do
    case $kind in archlinux) end=pkg.tar.zst ;; *) end=$kind ;; esac
    "$dir/nfpm" package --config "$dir/nfpm.yaml" --packager "$kind" --target "$out/telltop-linux-$(uname -m).$end"
done
