#!/usr/bin/env bash
# Install the TLA+ proof system (tlapm 1.6.0-pre, Linux x86-64) into DIR (default:
# ~/.local/share/tlaps, outside the repository), verify its SHA-256, and print the path of tlapm.
#   TLAPM="$(scripts/fetch-tlaps.sh)" spec/prove.sh
# "1.6.0-pre" is a rolling release: its files are replaced under the same name. When the sum no longer
# matches, read what changed, run spec/prove.sh with the new build, and only then change the sum here.
set -euo pipefail
version=1.6.0-pre
sha256=ad8a2d44cc23f606ec7503448390fa0a26fbfa7a5c4d32c85fa71d78af2d01e8
dir="${1:-$HOME/.local/share/tlaps}"
name="tlapm-$version-x86_64-linux-gnu.tar.gz"
tar="$dir/$name"

if [[ ! -x "$dir/tlapm/bin/tlapm" ]] || ! sha256sum --check --status <<<"$sha256  $tar"; then
  mkdir -p "$dir"
  curl -fsSL --retry 3 -o "$tar.part" "https://github.com/tlaplus/tlapm/releases/download/$version/$name"
  sha256sum --check --quiet <<<"$sha256  $tar.part" >&2
  rm -rf "$dir/tlapm"
  tar -xzf "$tar.part" -C "$dir"
  mv "$tar.part" "$tar"
fi
echo "$dir/tlapm/bin/tlapm"
