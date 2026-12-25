#!/usr/bin/env bash
# Draws nights at random with everything that can go wrong, stacks them, and lists those with a step that is wrong
# although the report doesn't say so. It takes a kind of night, or `all`, and how many of each:
#
#   scripts/random-nights.sh all 10
#   scripts/random-nights.sh battery 200 main
#
# With an older version at the end, that one stacks the same nights too. The search then fails if a night was right
# before and is wrong now, or has no sky model any more. Look at the sums of both as well: a version that lists every
# step as unconfirmed is never wrong. Expect about two nights a second. Without anything, it lists the kinds. To add one, see
# crates/cli/tests/sky_model/kinds.rs.
#
# START=200 begins with another night, to try some that nobody has tried yet. KEEP=<folder> keeps the photos.
set -euo pipefail
cd "$(dirname "$0")/.."

search() {
  cargo test --quiet --package star-line-cli --test sky_model -- --ignored --nocapture random_nights::search
}
start=${START:-0}
if (($# < 2 || $# > 3)) || [[ ! $2$start =~ ^[0-9]+$ ]]; then
  sed -n '2,/^set/s/^# \{0,1\}//p' "$0"
  RANDOM_NIGHTS="" search
  exit 2
fi
export RANDOM_NIGHTS="$1 $start $((start + $2))"
if [[ -n ${3:-} ]]; then
  RANDOM_NIGHTS_AGAINST=$(scripts/older-command.sh "$3")
  export RANDOM_NIGHTS_AGAINST
fi
if [[ -n ${KEEP:-} ]]; then
  mkdir -p "$KEEP"
  RANDOM_NIGHTS_KEPT=$(cd "$KEEP" && pwd)
  export RANDOM_NIGHTS_KEPT
fi
search
