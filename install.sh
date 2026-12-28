#!/bin/sh
# Gets the newest showmei for this computer, checks it, and puts it in ~/.local/bin.
#   curl -fsSL https://raw.githubusercontent.com/kenhuiskh/showmei/main/install.sh | sh
set -eu
from=${SHOWMEI_FROM:-https://github.com/kenhuiskh/showmei/releases/latest/download}
to=${SHOWMEI_TO:-$HOME/.local/bin}
case $(uname -s) in Darwin) os=mac ;; Linux) os=linux ;; *) echo "showmei runs on macOS and Linux" >&2; exit 1 ;; esac
case $(uname -m) in arm64 | aarch64) cpu=arm64 ;; x86_64 | amd64) cpu=x64 ;; *) echo "there is no showmei for $(uname -m)" >&2; exit 1 ;; esac
name=showmei-$os-$cpu.tar.gz
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
curl -fsSL -o "$tmp/$name" "$from/$name"
curl -fsSL -o "$tmp/SHA256SUMS" "$from/SHA256SUMS"
sum=$( (shasum -a 256 "$tmp/$name" 2>/dev/null || sha256sum "$tmp/$name") | cut -d' ' -f1)
grep -q "^$sum  $name\$" "$tmp/SHA256SUMS" || { echo "the download is not the published file, so nothing was installed" >&2; exit 1; }
tar -xzf "$tmp/$name" -C "$tmp"
mkdir -p "$to"
mv -f "$tmp/showmei" "$to/showmei"
echo "Installed $("$to/showmei" --version) in $to"
case ":$PATH:" in
  *":$to:"*) echo "Now run \"showmei\" in your app's folder." ;;
  *) echo "Now run \"$to/showmei\" in your app's folder. To type only \"showmei\", add $to to your PATH." ;;
esac
