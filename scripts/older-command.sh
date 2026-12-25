#!/usr/bin/env bash
# Builds the star-line command as it was in an older version (a commit, branch or tag), and prints where it is:
#
#   scripts/older-command.sh main
#
# The other scripts use it to compare. Each version is built once and kept in target/older.
set -euo pipefail
cd "$(dirname "$0")/.."

if (($# != 1)); then
  sed -n '2,/^set/s/^# \{0,1\}//p' "$0"
  exit 2
fi
commit=$(git rev-parse --verify --quiet "$1^{commit}") || {
  echo "There is no version called $1." >&2
  exit 2
}
older=$PWD/target/older
command=$older/star-line-$commit
if [[ ! -x $command ]]; then
  # The same folder each time, so that only what differs is compiled again.
  if [[ -e $older/source/.git ]]; then
    git -C "$older/source" checkout --quiet --force --detach "$commit"
  else
    git worktree add --quiet --force --detach "$older/source" "$commit"
  fi
  cargo build --quiet --locked --manifest-path "$older/source/Cargo.toml" --package star-line-cli \
    --target-dir "$older/build" >&2
  built=$older/build/debug/star-line
  [[ -e $built ]] || built=$built.exe
  cp "$built" "$command"
fi
echo "$command"
