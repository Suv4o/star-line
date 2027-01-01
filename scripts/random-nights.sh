#!/usr/bin/env bash
# Draws nights at random with everything that can go wrong, stacks them, and lists those that come out wrong. It takes
# what to look at, a kind of night or `all`, and how many of each:
#
#   scripts/random-nights.sh sky all 10
#   scripts/random-nights.sh land lit-walls 20 main
#
# `sky` lists the nights with a step between two frames that is wrong although the report doesn't say so. `land` lists
# those where the skyline is in the wrong place, the sky or the foreground has the wrong light, or trails are missing. `gaps`
# lists those with joins that are too dark, too bright or of another colour, with light of trails in front of branches, with
# specks, without a sky model, or with too little to look at. `moves` lists those where a frame isn't turned back to where the
# others are, although the camera moved, or is turned although it stood still, or where nobody can tell although there is
# enough land.
#
# `land` compares light in squares of 16 x 16 points. A square with less than half the light or more than twice as much counts
# as five.
#
# With an older version at the end, that one stacks the same nights too. The search then fails if a night is worse than
# before, or if one of the two versions fails. Look at the sums of both as well: a version that lists every step as
# unconfirmed is never wrong, and a little more in every night is a lot. Without a kind, it lists the kinds. To add one,
# see kinds.rs in crates/cli/tests: sky_model, foreground, short_gaps and camera_movement.
#
# START=200 begins with another night, to try some that nobody has tried yet. KEEP=<folder> keeps the photos.
set -euo pipefail
cd "$(dirname "$0")/.."

case ${1:-} in
  sky) tests=sky_model ;;
  land) tests=foreground ;;
  gaps) tests=short_gaps ;;
  moves) tests=camera_movement ;;
  *)
    sed -n '2,/^set/s/^# \{0,1\}//p' "$0"
    exit 2
    ;;
esac
shift
search() {
  cargo test --quiet --package star-line-cli --test "$tests" -- --ignored --nocapture nights::search
}
start=${START:-0}
if [[ ! $start =~ ^[0-9]+$ ]]; then
  echo "START has to be a number, not $start" >&2
  exit 2
fi
start=$((10#$start)) # so that 08 isn't read as octal
if (($# < 2 || $# > 3)) || [[ ! $2 =~ ^[0-9]+$ ]]; then
  RANDOM_NIGHTS="" search
  exit 2
fi
export RANDOM_NIGHTS="$1 $start $((start + 10#$2))"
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
