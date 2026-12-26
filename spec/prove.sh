#!/usr/bin/env bash
# Check every proof (*Proof.tla) with TLAPS. Exit 1 if an obligation is not proved or a proof is left out.
#   TLAPM=/path/to/tlapm  (default: where scripts/fetch-tlaps.sh puts it)
# Its cache is a temporary folder, so each run proves everything anew and leaves nothing here.
set -euo pipefail
cd "$(dirname "$0")"

TLAPM="${TLAPM:-$HOME/.local/share/tlaps/tlapm/bin/tlapm}"
[[ -x "$TLAPM" ]] || { echo "tlapm not found; run scripts/fetch-tlaps.sh or set TLAPM" >&2; exit 2; }

cache="$(mktemp -d)"; trap 'rm -rf "$cache"' EXIT
fail=0
for tla in *Proof.tla; do
  printf '%-14s ' "${tla%.tla}"
  if out="$("$TLAPM" --strict --cache-dir "$cache" "$tla" 2>&1)" && grep -q 'All [0-9]* obligations\? proved' <<<"$out"; then
    grep -oE 'All [0-9]+ obligations? proved' <<<"$out" | tail -1
  else
    echo "FAILED"; grep -E '^File .* characters|ERROR' <<<"$out" | head -20; fail=1
  fi
done
exit $fail
