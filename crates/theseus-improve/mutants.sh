#!/usr/bin/env bash
# Runs the model test (tests/model.rs) against each injected bug. Every mutant must be caught;
# exit 1 if one survives.
#   keel-like-hull  keel changes apply like hull ones (no sovereign in auto mode)
#   self-promote    a mode petition counts before the sovereign approves it
#   skip-gates      a change applies before its gates pass
set -uo pipefail
cd "$(dirname "$0")/../.."
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-target/improve}"
export MODEL_STEPS="${MODEL_STEPS:-10000}"
survived=0
# Each mutant runs twice: with the refinement check, and with the spec's properties alone.
for m in keel-like-hull self-promote skip-gates; do
  for refine in 1 0; do
    label="mutant-$m, $([ "$refine" = 1 ] && echo 'refinement + properties' || echo 'properties alone')"
    if out="$(MODEL_REFINE=$refine cargo test -q -p theseus-improve --features "mutant-$m" --test model 2>&1)"; then
      echo "$label: SURVIVED"
      survived=1
    else
      caught="$(grep -m1 -oE '(invariant|action property|Fantasy.tla property) violated: [A-Za-z]+|the store and SelfImprove.tla disagree on whether the step is enabled|the store.s state is not the spec.s' <<<"$out")"
      step="$(grep -m1 -oE '^after .*' <<<"$out")"
      echo "$label: caught by ${caught:-a panic} ($step)"
    fi
  done
done
exit $survived
