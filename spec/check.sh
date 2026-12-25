#!/usr/bin/env bash
# Model-check every TLA+ spec with TLC. Exit 1 if any check fails.
#   TLA2TOOLS=/path/to/tla2tools.jar  (default: mise http-tla2tools)
#   JAVA="java"                         (default: PATH java, else mise java)
set -euo pipefail
cd "$(dirname "$0")"

TLA2TOOLS="${TLA2TOOLS:-$(ls -d "$HOME"/.local/share/mise/installs/http-tla2tools/*/tla2tools.jar 2>/dev/null | tail -1)}"
[[ -f "${TLA2TOOLS:-}" ]] || { echo "tla2tools.jar not found; set TLA2TOOLS" >&2; exit 2; }
if [[ -z "${JAVA:-}" ]]; then
  if java -version >/dev/null 2>&1; then JAVA=java; else JAVA="mise x java@21 -- java"; fi
fi

meta="$(mktemp -d)"; trap 'rm -rf "$meta"' EXIT
fail=0
for cfg in *.cfg; do
  mod="${cfg%.cfg}"
  printf '%-14s ' "$mod"
  out="$($JAVA -XX:+UseParallelGC -Djava.io.tmpdir="$meta" -cp "$TLA2TOOLS" tlc2.TLC -workers auto -nowarning -lncheck final \
          -metadir "$meta/$mod" -config "$cfg" "$mod.tla" 2>&1 || true)"
  if grep -q "Model checking completed. No error has been found." <<<"$out"; then
    grep -oE '[0-9,]+ distinct states found' <<<"$out" | tail -1
  else
    echo "FAILED"; grep -E '^Error|violated' <<<"$out" | head -5; fail=1
  fi
done
exit $fail
