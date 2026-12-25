#!/usr/bin/env bash
# Installs `theseus` into ~/.local/bin (or $PREFIX/bin). Run it again to upgrade.
#   ./install.sh                 # then: theseus
#   PREFIX=/usr/local ./install.sh
#   THESEUS_NO_FONTS=1 ./install.sh   # leaves your fonts alone
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
prefix="${PREFIX:-$HOME/.local}"

if command -v mise >/dev/null 2>&1; then
  (cd "$here" && mise install --yes >/dev/null)
  cargo=(mise x -C "$here" -- cargo)
elif command -v cargo >/dev/null 2>&1; then
  cargo=(cargo)
else
  echo "theseus needs Rust. Install it with one of:" >&2
  echo "  curl https://mise.run | sh            # then run ./install.sh again" >&2
  echo "  curl https://sh.rustup.rs -sSf | sh   # then run ./install.sh again" >&2
  exit 1
fi

echo "Building theseus (the first build takes a few minutes)…"
"${cargo[@]}" install --quiet --locked --force --path "$here/crates/theseus" --root "$prefix"

bin="$prefix/bin/theseus"
echo "Installed $bin"
# Adds the fonts this computer lacks for what Theseus shows, to your own font folder. It says in
# a line how that went; Theseus is installed either way.
if [ "${THESEUS_NO_FONTS:-}" != 1 ]; then
  "$bin" fonts install 2>&1 || true
fi
case ":$PATH:" in
  *":$prefix/bin:"*) echo "Run: theseus" ;;
  *) echo "Add $prefix/bin to your PATH, for example:"
     echo "  echo 'export PATH=\"$prefix/bin:\$PATH\"' >> ~/.bashrc && exec \$SHELL"
     echo "Or run it now as: $bin" ;;
esac
