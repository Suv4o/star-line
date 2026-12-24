#!/usr/bin/env bash
# Plants small mistakes in the engine, one at a time and in a copy, and lists those that the tests don't notice.
# It takes the tests to run, by the name of their file in crates/cli/tests, and the engine's files to change:
#
#   scripts/plant-mistakes.sh order crates/engine/src/order.rs
#
# Expect about ten mistakes a minute. Afterwards target/mutants.out holds each mistake and what the tests said.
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

# cargo-mutants would check this in the engine's crate, but the engine's tests are the command's.
if ! cargo test --quiet --package star-line-cli --test "$tests"; then
  echo "The tests have to pass before mistakes are planted."
  exit 1
fi
# Each test runs the command many times, and all of its threads would bring the computer to a halt.
export RAYON_NUM_THREADS=1 RUST_TEST_THREADS=2
# It fails if a mistake goes unnoticed, which is what the last lines are for.
cargo mutants "${files[@]}" --jobs 2 --baseline skip --timeout 60 --output target \
  --test-package star-line-cli -- --test "$tests" || true

found=target/mutants.out
count() { wc -l <"$found/$1.txt" | tr -d ' '; }
echo "Noticed: $(count caught), and $(count timeout) that never finished. Not noticed: $(count missed)."
cat "$found/missed.txt"
