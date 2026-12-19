#!/usr/bin/env bash
# Dispatcher trace validation: run the scenarios of crates/theseus/tests/dispatch_trace.rs (the
# real `theseus dispatch` on a parent Task's proposed children, roles on canned turns, the
# sovereign answering the gates between processes; clean, and crashed after every crew, loop and
# gate event of every dispatch process, then dispatched again), export each run's crew events, its
# constants and its final ledger as a trace, and check with TLC (DispatchTrace.tla) that every
# trace is a behavior of Dispatch.tla. Exit 1 if one is not.
#
# The scenarios in which the dispatcher is known to break the spec are checked too, and must
# still be rejected: one that passes is a closed gap, to be moved to the passing scenarios (exit 1).
#
#   dispatch-trace-check.sh                   export fresh traces and check them
#   dispatch-trace-check.sh --keep FILE       the same, keeping the exported traces in FILE
#   dispatch-trace-check.sh FILE              check the traces in FILE (a block the exporter wrote)
#   TLA2TOOLS=/path/to/tla2tools.jar  (default: mise http-tla2tools)
#   JAVA="java"                         (default: PATH java, else mise java)
#   CARGO_TARGET_DIR                    (default: target/dtrace)
set -euo pipefail
spec="$(cd "$(dirname "$0")" && pwd)"
root="$(dirname "$spec")"

keep="" given=""
case "${1:-}" in
  --keep) keep="${2:?--keep needs a file}" ;;
  "") ;;
  *) given="$1"; [[ -s "$given" ]] || { echo "no traces in $given" >&2; exit 2; } ;;
esac

TLA2TOOLS="${TLA2TOOLS:-$(ls -d "$HOME"/.local/share/mise/installs/http-tla2tools/*/tla2tools.jar 2>/dev/null | tail -1)}"
[[ -f "${TLA2TOOLS:-}" ]] || { echo "tla2tools.jar not found; set TLA2TOOLS" >&2; exit 2; }
if [[ -z "${JAVA:-}" ]]; then
  if java -version >/dev/null 2>&1; then JAVA=java; else JAVA="mise x java@21.0.13.1+2.0.LTS -- java"; fi
fi

work="$(mktemp -d)"; trap 'rm -rf "$work"' EXIT

if [[ -n "$given" ]]; then
  cp "$given" "$work/traces.tla"
else
  echo "== running the dispatch scenarios: the theseus binary, crashed after every crew, loop and gate event"
  (cd "$root" && CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-target/dtrace}" \
    THESEUS_TRACE_OUT="$work/traces.tla" THESEUS_DISPATCH_GAPS_OUT="$work/gaps" \
    mise x -- cargo test -q -p theseus --test dispatch_trace export_dispatch_traces -- --exact --nocapture) \
    | grep -E '^wrote|^error|panicked' || true
  [[ -s "$work/traces.tla" ]] || { echo "FAIL: the scenarios wrote no traces" >&2; exit 1; }
  [[ -z "$keep" ]] || cp "$work/traces.tla" "$keep"
fi

# Checks a traces block with TLC: DispatchTrace.tla with its sample block replaced. Sets $out.
check() {
  local traces="$1" dir="$work/$2"
  mkdir -p "$dir"
  awk -v traces="$traces" '
    /^\\\* BEGIN TRACES/ { print; while ((getline line < traces) > 0) print line; skip = 1; next }
    /^\\\* END TRACES/   { skip = 0 }
    !skip
  ' "$spec/DispatchTrace.tla" > "$dir/DispatchTrace.tla"
  cp "$spec/Dispatch.tla" "$spec/DispatchTrace.cfg" "$dir/"
  out="$(cd "$dir" && $JAVA -XX:+UseParallelGC -Djava.io.tmpdir="$work" -cp "$TLA2TOOLS" tlc2.TLC -workers auto -nowarning \
          -metadir "$dir/meta" -config DispatchTrace.cfg DispatchTrace.tla 2>&1 || true)"
  grep -q "Model checking completed. No error has been found." <<<"$out"
}

# Names the scenario and the event the spec would not take, from the last state TLC printed.
locate() {
  local traces="$1"
  grep -E '^Error|violated|^Deadlock' <<<"$out" | head -5
  local t l
  t="$(grep -oE '^/\\ t = [0-9]+' <<<"$out" | tail -1 | grep -oE '[0-9]+$' || true)"
  l="$(grep -oE '^/\\ l = [0-9]+' <<<"$out" | tail -1 | grep -oE '[0-9]+$' || true)"
  [[ -n "$t" && -n "$l" ]] || return 0
  awk -v t="$t" -v l="$l" '
    /^TraceNames ==/   { names = 1; next }
    names && /^>>/     { names = 0 }
    names              { if (++n == t) { sub(/^ +/, ""); sub(/,$/, ""); print "scenario: " $0 } }
    /^Traces ==/       { traces = 1; next }
    traces && /^>>/    { traces = 0 }
    traces && /^  <</  { k++; j = 0; next }
    traces && /^    \[/ && k == t { if (++j == l) { sub(/^ +/, ""); sub(/,$/, ""); print "event " l ": " $0 } }
  ' "$traces"
}

echo "== checking them against Dispatch.tla with TLC"
if ! check "$work/traces.tla" main; then
  echo "FAIL"
  locate "$work/traces.tla"
  echo "spec state before it:"
  awk '/^State [0-9]+:/ { block = "" } /^State [0-9]+:/, /^$/ { block = block $0 "\n" } END { printf "%s", block }' <<<"$out"
  exit 1
fi
grep -E 'Finished computing initial states|distinct states found' <<<"$out"
echo "PASS: every observed dispatch is a behavior of Dispatch"

shopt -s nullglob
gaps=("$work"/gaps/*.tla)
[[ ${#gaps[@]} -gt 0 ]] || exit 0
echo "== checking the ${#gaps[@]} known gaps, each of which Dispatch must still reject"
for gap in "${gaps[@]}"; do
  if check "$gap" "gap-$(basename "$gap" .tla)"; then
    echo "FAIL: a known gap now passes; move its scenario from gaps() to scenarios() in dispatch_trace.rs"
    awk '/^TraceNames ==/ { getline; sub(/^ +/, ""); print "scenario: " $0; exit }' "$gap"
    exit 1
  fi
  echo "KNOWN GAP: the dispatcher still breaks Dispatch here"
  locate "$gap"
done
exit 0
