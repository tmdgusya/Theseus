#!/usr/bin/env bash
# Logbook trace validation: drive the real `theseus` binary through the scenarios of
# crates/theseus/tests/logbook_trace.rs (waking and dream entries, corrections, the captain's
# decisions, a crash, a crew run), export each logbook it leaves as a trace, and check with TLC
# (LogbookTrace.tla) that every trace is a behavior of Logbook.tla. Exit 1 if one is not.
#
# The scenarios in which the binary is known to break the spec are checked too, and must still be
# rejected: one that passes is a closed gap, to be moved to the passing scenarios (exit 1).
#
#   logbook-trace-check.sh                   export fresh traces from the binary and check them
#   logbook-trace-check.sh --keep FILE       the same, keeping the exported traces in FILE
#   logbook-trace-check.sh FILE              check the traces in FILE (a block the exporter wrote)
#   TLA2TOOLS=/path/to/tla2tools.jar  (default: mise http-tla2tools)
#   JAVA="java"                         (default: PATH java, else mise java)
#   CARGO_TARGET_DIR                    (default: target/keel)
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
  echo "== running the logbook scenarios against the theseus binary"
  (cd "$root" && CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-target/keel}" \
    THESEUS_LOGBOOK_TRACE_OUT="$work/traces.tla" THESEUS_LOGBOOK_GAPS_OUT="$work/gaps.tla" \
    mise x -- cargo test -q -p theseus --test logbook_trace export_logbook_traces_for_tlc -- --exact --nocapture) \
    | grep -E '^wrote|^error|panicked' || true
  [[ -s "$work/traces.tla" ]] || { echo "FAIL: the scenarios wrote no traces" >&2; exit 1; }
  [[ -z "$keep" ]] || cp "$work/traces.tla" "$keep"
fi

# Checks a traces block with TLC: LogbookTrace.tla with its sample block replaced. Sets $out.
check() {
  local traces="$1" dir="$work/$2"
  mkdir -p "$dir"
  awk -v traces="$traces" '
    /^\\\* BEGIN TRACES/ { print; while ((getline line < traces) > 0) print line; skip = 1; next }
    /^\\\* END TRACES/   { skip = 0 }
    !skip
  ' "$spec/LogbookTrace.tla" > "$dir/LogbookTrace.tla"
  cp "$spec/Logbook.tla" "$spec/LogbookTrace.cfg" "$dir/"
  out="$(cd "$dir" && $JAVA -XX:+UseParallelGC -Djava.io.tmpdir="$work" -cp "$TLA2TOOLS" tlc2.TLC -workers auto -nowarning \
          -metadir "$dir/meta" -config LogbookTrace.cfg LogbookTrace.tla 2>&1 || true)"
  grep -q "Model checking completed. No error has been found." <<<"$out"
}

# Names the scenario and the event the spec would not take, from the last state TLC printed.
diagnose() {
  local traces="$1"
  grep -E '^Error|violated|^Deadlock' <<<"$out" | head -5
  local t l
  t="$(grep -oE '^/\\ t = [0-9]+' <<<"$out" | tail -1 | grep -oE '[0-9]+$' || true)"
  l="$(grep -oE '^/\\ l = [0-9]+' <<<"$out" | tail -1 | grep -oE '[0-9]+$' || true)"
  [[ -n "$t" && -n "$l" ]] || return 0
  awk -v t="$t" -v l="$l" '
    /^TraceNames ==/ { names = 1; next }
    names && /^>>/   { names = 0 }
    names            { if (++n == t) { sub(/^ +/, ""); print "scenario: " $0 } }
    /^Traces ==/     { traces = 1; next }
    traces && /^  <</ { k++; j = 0; next }
    traces && /^    \[/ && k == t { if (++j == l) { sub(/^ +/, ""); print "event " l ": " $0 } }
  ' "$traces"
  echo "spec state before it:"
  awk '/^State [0-9]+:/ { block = "" } /^State [0-9]+:/, /^$/ { block = block $0 "\n" } END { printf "%s", block }' <<<"$out"
}

echo "== checking them against Logbook.tla with TLC"
if ! check "$work/traces.tla" main; then
  echo "FAIL"
  diagnose "$work/traces.tla"
  exit 1
fi
grep -E 'Finished computing initial states|distinct states found' <<<"$out"
echo "PASS: every observed logbook is a behavior of Logbook"

[[ -s "$work/gaps.tla" ]] || exit 0
echo "== checking the known gaps, which Logbook must still reject"
if check "$work/gaps.tla" gaps; then
  echo "FAIL: a known gap now passes; move its scenario from gaps() to full() in logbook_trace.rs"
  exit 1
fi
echo "KNOWN GAP: the binary still breaks Logbook here"
diagnose "$work/gaps.tla"
exit 0
