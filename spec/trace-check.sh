#!/usr/bin/env bash
# Trace validation: drive the real `theseus` binary through every crash scenario of
# crates/theseus/tests/crash_matrix.rs (no crash, each single crash point, each pair), then check
# every observed event sequence against Journal.tla with TLC (JournalTrace.tla). Exit 1 if a trace
# is not a behavior of the spec or breaks one of its invariants.
#   TLA2TOOLS=/path/to/tla2tools.jar  (default: mise http-tla2tools)
#   JAVA="java"                         (default: PATH java, else mise java)
#   CARGO_TARGET_DIR                    (default: target/keel)
set -euo pipefail
spec="$(cd "$(dirname "$0")" && pwd)"
root="$(dirname "$spec")"

TLA2TOOLS="${TLA2TOOLS:-$(ls -d "$HOME"/.local/share/mise/installs/http-tla2tools/*/tla2tools.jar 2>/dev/null | tail -1)}"
[[ -f "${TLA2TOOLS:-}" ]] || { echo "tla2tools.jar not found; set TLA2TOOLS" >&2; exit 2; }
if [[ -z "${JAVA:-}" ]]; then
  if java -version >/dev/null 2>&1; then JAVA=java; else JAVA="mise x java@21.0.13.1+2.0.LTS -- java"; fi
fi

work="$(mktemp -d)"; trap 'rm -rf "$work"' EXIT

echo "== running the crash scenarios against the theseus binary"
(cd "$root" && CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-target/keel}" THESEUS_TRACE_OUT="$work/traces.tla" \
  "${CARGO:-cargo}" test -q -p theseus --test crash_matrix export_traces_for_tlc -- --exact --nocapture) \
  | grep -E '^wrote|^error|panicked' || true
[[ -s "$work/traces.tla" ]] || { echo "FAIL: the scenarios wrote no traces" >&2; exit 1; }

# JournalTrace.tla with its sample block replaced by the fresh traces.
awk -v traces="$work/traces.tla" '
  /^\\\* BEGIN TRACES/ { print; while ((getline line < traces) > 0) print line; skip = 1; next }
  /^\\\* END TRACES/   { skip = 0 }
  !skip
' "$spec/JournalTrace.tla" > "$work/JournalTrace.tla"
cp "$spec/Journal.tla" "$spec/JournalTrace.cfg" "$work/"

echo "== checking them against Journal.tla with TLC"
out="$(cd "$work" && $JAVA -XX:+UseParallelGC -Djava.io.tmpdir="$work" -cp "$TLA2TOOLS" tlc2.TLC -workers auto -nowarning \
        -metadir "$work/meta" -config JournalTrace.cfg JournalTrace.tla 2>&1 || true)"
if grep -q "Model checking completed. No error has been found." <<<"$out"; then
  grep -E 'Finished computing initial states|distinct states found' <<<"$out"
  echo "PASS: every observed trace is a behavior of Journal"
  exit 0
fi

echo "FAIL"
grep -E '^Error|violated|^Deadlock' <<<"$out" | head -5
# Name the scenario and the event the spec would not take, from the last state TLC printed.
t="$(grep -oE '^/\\ t = [0-9]+' <<<"$out" | tail -1 | grep -oE '[0-9]+$' || true)"
l="$(grep -oE '^/\\ l = [0-9]+' <<<"$out" | tail -1 | grep -oE '[0-9]+$' || true)"
if [[ -n "$t" && -n "$l" ]]; then
  awk -v t="$t" -v l="$l" '
    /^TraceNames ==/ { names = 1; next }
    names && /^>>/   { names = 0 }
    names            { if (++n == t) { sub(/^ +/, ""); print "scenario: " $0 } }
    /^Traces ==/     { traces = 1; next }
    traces && /^  <</ { k++; j = 0; next }
    traces && /^    \[/ && k == t { if (++j == l) { sub(/^ +/, ""); print "event " l ": " $0 } }
  ' "$work/traces.tla"
  echo "spec state before it:"
  awk '/^State [0-9]+:/ { block = "" } /^State [0-9]+:/, /^$/ { block = block $0 "\n" } END { printf "%s", block }' <<<"$out"
fi
exit 1
