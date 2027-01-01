#!/usr/bin/env bash
# Plants mistakes, one at a time and in a copy of the repo, and lists those that the tests don't notice.
#
# For the engine it finds small mistakes by itself. It takes the tests to run, by the names of their files in
# crates/cli/tests with commas between them, and the engine's files to change:
#
#   scripts/plant-mistakes.sh order crates/engine/src/order.rs
#   scripts/plant-mistakes.sh left_out,order crates/engine/src/steps.rs
#   SAMPLE=40 scripts/plant-mistakes.sh sky_model crates/engine/src/sky_model.rs crates/engine/src/lens.rs
#
# Then it also halves and doubles each number in the constants of these files. SAMPLE tries only about so many of the
# other mistakes, spread evenly over the files, and others the next time. Both parts first say how long they can take.
# Afterwards target/mutants.out and target/planted/said hold each mistake and what the tests said.
#
# For mistakes of your own, also in the page, write a list:
#
#   scripts/plant-mistakes.sh target/mistakes.txt
#
# Each mistake begins with the tests to run and the file to change. Tests of the page go by the names of their files in
# crates/app/page/tests. Then come the text to replace, exactly as it is in the file, and the text to put there. Without
# the second, the first is taken out:
#
#   left_out,order crates/engine/src/test_shots.rs
#   -const ALIKE: usize = 3;
#   +const ALIKE: usize = 2;
#
#   noticed crates/app/page/src/noticed.ts
#   -photo.isCutShort && night.isUsed(photo)
#   +photo.isCutShort
#
# For the engine, file::name runs only the test with this name, or all that have it in their names, and says which. That
# shows in a short time whether a new test notices the fault it was written for:
#
#   camera_movement::what_the_stars_dont_confirm crates/engine/src/camera.rs
#   -if change < UNSETTLED && best
#   +if best
#
# If one of them can't be planted, because its text isn't there or is there twice, it says so and plants none.
set -euo pipefail
cd "$(dirname "$0")/.."

# The copies would share this folder, and then the tests could run on what another copy has built.
unset CARGO_TARGET_DIR CARGO_BUILD_TARGET_DIR
# Each test runs the command many times, and all of its threads would bring the computer to a halt.
export RAYON_NUM_THREADS=1 RUST_TEST_THREADS=2 AT_ONCE=2

# Runs something that takes long, and ends it when this script is stopped.
long() {
  "$@" &
  wait $!
}
trap 'kill -INT $(jobs -p) 2>/dev/null; wait; exit 130' INT TERM

if (($# == 1)) && [[ -f $1 ]]; then
  exec node scripts/planting.ts list "$1"
fi
if (($# < 2)); then
  sed -n '2,/^set/s/^# \{0,1\}//p' "$0"
  exit 2
fi
if ! cargo mutants --version >/dev/null 2>&1; then
  echo "This needs cargo-mutants: cargo install cargo-mutants --locked"
  exit 2
fi
if ! command -v node >/dev/null; then
  echo "This needs Node, to change the numbers in constants: https://nodejs.org"
  exit 2
fi
names=$1
shift
if [[ $* == *graphics_card* ]]; then
  export STAR_LINE_NEEDS_GRAPHICS_CARD=1
fi
node scripts/planting.ts check "$names" "$@"
IFS=, read -ra each <<<"$names"
tests=()
for name in "${each[@]}"; do
  tests+=(--test "$name")
done
files=()
for file in "$@"; do
  files+=(--file "$file")
done

mistakes=$(cargo mutants "${files[@]}" --list | wc -l | tr -d ' ')
if ((mistakes == 0)); then
  echo "There is nothing to change in $*."
  exit 2
fi

# cargo-mutants would check this in the engine's crate, but the engine's tests are the command's.
cargo test --quiet --package star-line-cli "${tests[@]}" --no-run
SECONDS=0
if ! cargo test --quiet --package star-line-cli "${tests[@]}"; then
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
echo "$mistakes mistakes, about $((mistakes * (took + 10) / AT_ONCE / 60 + 2)) minutes."

# It fails if a mistake goes unnoticed, which is what the last lines are for.
long cargo mutants "${files[@]}" "${share[@]}" --jobs "$AT_ONCE" --baseline skip --timeout "$limit" --output target \
  --test-package star-line-cli -- "${tests[@]}" || true

found=target/mutants.out
count() { wc -l <"$found/$1.txt" | tr -d ' '; }
if (($(count timeout) > 0)); then
  echo "Not finished after $limit seconds, so nobody knows whether a test notices them:"
  cat "$found/timeout.txt"
fi
echo "Couldn't be built, so they don't count: $(count unviable)."
echo "Noticed: $(count caught). Not finished: $(count timeout). Not noticed: $(count missed)."
cat "$found/missed.txt"

echo
echo "The numbers in constants, halved and doubled:"
long node scripts/planting.ts numbers "$names" "$@"
