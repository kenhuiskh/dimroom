#!/bin/sh
# Packs showmei for someone who has no Rust: dist/showmei-<version>-<system>.tar.gz, and its checksum.
# Usage: scripts/release.sh [target]   such as x86_64-apple-darwin, after "rustup target add" it.
set -eu
cd "$(dirname "$0")/.."
target=${1:-$(rustc -vV | sed -n 's/^host: //p')}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
cargo build --release --locked --target "$target"
mkdir -p dist
name=showmei-$version-$target
tar -czf "dist/$name.tar.gz" -C "target/$target/release" showmei
(cd dist && shasum -a 256 "$name.tar.gz" > "$name.tar.gz.sha256")
ls -lh "dist/$name.tar.gz"
