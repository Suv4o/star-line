#!/usr/bin/env bash
# Plants small mistakes in the engine, one at a time and in a copy, and lists those that the tests don't notice.
# It takes the tests to run, by the name of their file in crates/cli/tests, and the engine's files to change:
#
#   scripts/plant-mistakes.sh order crates/engine/src/order.rs
#   SAMPLE=40 scripts/plant-mistakes.sh sky_model crates/engine/src/sky_model.rs crates/engine/src/lens.rs
#
# SAMPLE tries about so many of them, spread evenly over the files, and others the next time. First it says how long
# all of it can take. Afterwards target/mutants.out holds each mistake and what the tests said.
set -euo pipefail
cd "$(dirname "$0")/.."

if (($# < 2)); then
  sed -n '2,/^set/s/^# \{0,1\}//p' "$0"
  exit 2
fi
if ! cargo mutants --version >/dev/null 2>&1; then
  echo "This needs cargo-mutants: cargo install cargo-mutants --locked"
  exit 2
fi
tests=$1
shift
files=()
for file in "$@"; do
  files+=(--file "$file")
done

# Each test runs the command many times, and all of its threads would bring the computer to a halt.
export RAYON_NUM_THREADS=1 RUST_TEST_THREADS=2
at_once=2

mistakes=$(cargo mutants "${files[@]}" --list | wc -l | tr -d ' ')
if ((mistakes == 0)); then
  echo "There is nothing to change in $*."
  exit 2
fi

# cargo-mutants would check this in the engine's crate, but the engine's tests are the command's.
cargo test --quiet --package star-line-cli --test "$tests" --no-run
SECONDS=0
if ! cargo test --quiet --package star-line-cli --test "$tests"; then
  echo "The tests have to pass before mistakes are planted."
  exit 1
fi
# A mistake that makes the tests run on without end is stopped after this. With less, slow tests would never get to
# the one that notices the mistake.
took=$SECONDS
limit=$((took * 3 + 30))

sample=${SAMPLE:-$mistakes}
parts=$(((mistakes + sample / 2) / sample))
share=(--shard 0/1)
if ((parts > 1)); then
  share=(--shard "$((RANDOM % parts))/$parts" --sharding round-robin)
  echo "Trying one in $parts of $mistakes mistakes."
  mistakes=$((mistakes / parts))
fi
# Building takes a minute or two at first, and then a few seconds for each.
echo "$mistakes mistakes, about $((mistakes * (took + 10) / at_once / 60 + 2)) minutes."

# It fails if a mistake goes unnoticed, which is what the last lines are for.
cargo mutants "${files[@]}" "${share[@]}" --jobs "$at_once" --baseline skip --timeout "$limit" --output target \
  --test-package star-line-cli -- --test "$tests" || true

found=target/mutants.out
count() { wc -l <"$found/$1.txt" | tr -d ' '; }
if (($(count timeout) > 0)); then
  echo "Not finished after $limit seconds, so nobody knows whether a test notices them:"
  cat "$found/timeout.txt"
fi
echo "Couldn't be built, so they don't count: $(count unviable)."
echo "Noticed: $(count caught). Not finished: $(count timeout). Not noticed: $(count missed)."
cat "$found/missed.txt"
