#!/usr/bin/env bash
# Download tla2tools.jar 1.7.4 into DIR (default: target/tla), verify its SHA-256, and print its path.
#   TLA2TOOLS="$(scripts/fetch-tla.sh "$RUNNER_TEMP/tla")" spec/check.sh
set -euo pipefail
version=1.7.4
sha256=936a262061c914694dfd669a543be24573c45d5aa0ff20a8b96b23d01e050e88
dir="${1:-target/tla}"
jar="$dir/tla2tools-$version.jar"

if [[ ! -f "$jar" ]] || ! sha256sum --check --status <<<"$sha256  $jar"; then
  mkdir -p "$dir"
  curl -fsSL --retry 3 -o "$jar.part" \
    "https://github.com/tlaplus/tlaplus/releases/download/v$version/tla2tools.jar"
  sha256sum --check --quiet <<<"$sha256  $jar.part" >&2
  mv "$jar.part" "$jar"
fi
echo "$jar"
