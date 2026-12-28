#!/bin/sh
# Packs dimroom for people who have no Rust, all from one Mac: dist/dimroom-<system>.tar.gz and dist/SHA256SUMS.
# Usage: scripts/release.sh [target...]   All four systems when none is given.
set -eu
cd "$(dirname "$0")/.."
[ $# -gt 0 ] || set -- aarch64-apple-darwin x86_64-apple-darwin aarch64-unknown-linux-musl x86_64-unknown-linux-musl
# Rust's own linker is enough for Linux, because nothing here is written in C.
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld
rustup target add "$@"
rm -rf dist && mkdir dist
for target in "$@"; do
  cargo build --release --locked --target "$target"
  case $target in *apple*) os=mac ;; *) os=linux ;; esac
  case $target in aarch64*) cpu=arm64 ;; *) cpu=x64 ;; esac
  COPYFILE_DISABLE=1 tar --no-xattrs -czf "dist/dimroom-$os-$cpu.tar.gz" -C "target/$target/release" dimroom
done
(cd dist && shasum -a 256 -- *.tar.gz > SHA256SUMS)
ls -lh dist
