#!/usr/bin/env bash
# Builds the star-line command as it was in an older version (a commit, branch or tag), and prints where it is:
#
#   scripts/older-command.sh main
#   scripts/older-command.sh main release
#
# The other scripts use it to compare what both versions do. To compare how fast they are, ask for the release build and
# build the new version with --release too: a development build is slower. Each build is made once and kept in
# target/older.
set -euo pipefail
cd "$(dirname "$0")/.."

if (($# < 1 || $# > 2)) || [[ ${2:-release} != release ]]; then
  sed -n '2,/^set/s/^# \{0,1\}//p' "$0"
  exit 2
fi
commit=$(git rev-parse --verify --quiet "$1^{commit}") || {
  echo "There is no version called $1." >&2
  exit 2
}
older=$PWD/target/older
command=$older/star-line-$commit${2:+-release}
if [[ ! -x $command ]]; then
  # The same folder each time, so that only what differs is compiled again.
  if [[ -e $older/source/.git ]]; then
    git -C "$older/source" checkout --quiet --force --detach "$commit"
  else
    git worktree add --quiet --force --detach "$older/source" "$commit"
  fi
  cargo build --quiet --locked --manifest-path "$older/source/Cargo.toml" --package star-line-cli \
    --target-dir "$older/build" ${2:+--release} >&2
  built=$older/build/${2:-debug}/star-line
  [[ -e $built ]] || built=$built.exe
  cp "$built" "$command"
fi
echo "$command"
