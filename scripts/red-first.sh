#!/usr/bin/env bash
# Lists the tests that prove nothing new: those that were added or changed since an older version, and pass with
# that version's command too.
#
#   scripts/red-first.sh main
#
# A test for a feature or a fix has to fail there. One that passes doesn't notice when its fix is missing, unless
# it guards what worked before. It looks at the tests in crates/cli/tests, and at the text of each test, not at the
# functions that it calls.
set -euo pipefail
cd "$(dirname "$0")/.."

if (($# != 1)); then
  sed -n '2,/^set/s/^# \{0,1\}//p' "$0"
  exit 2
fi
older=$(scripts/older-command.sh "$1")

# Each test in one line: its name, then its text.
tests_in() {
  awk '/^ *#\[test\]/ { inside = 1; name = ""; text = ""; end = $0; sub(/#.*/, "}", end) }
    inside && name == "" && /^ *fn / { name = $2; sub(/\(.*/, "", name) }
    inside { text = text $0 "\001" }
    inside && $0 == end { print name "\t" text; inside = 0 }' | sort
}

passed=0
failed=0
while IFS= read -r file; do
  changed=$(comm -23 <(tests_in <"$file") <(git show "$1:$file" 2>/dev/null | tests_in) | cut -f 1)
  [[ -n $changed ]] || continue
  # A file in a folder belongs to the tests that are named like the folder.
  target=${file#crates/cli/tests/}
  target=${target%%/*}
  # The tests fail on purpose, so what matters is only what each one says.
  # shellcheck disable=SC2086
  said=$(STAR_LINE_COMMAND=$older cargo test --quiet --package star-line-cli --test "${target%.rs}" -- \
    --format pretty $changed 2>&1) || true
  while IFS= read -r name; do
    result=$(sed -nE "s/^test (.*::)?$name( - should panic)? \.\.\. (ok|FAILED|ignored).*/\3/p" <<<"$said")
    if [[ $result == ok ]]; then
      echo "passes with $1 too: $name"
      passed=$((passed + 1))
    elif [[ $result == FAILED ]]; then
      failed=$((failed + 1))
    elif [[ $result == ignored ]]; then
      echo "ignored, so it wasn't tried: $name"
    else
      echo "$name didn't run:"
      tail -n 20 <<<"$said"
      exit 1
    fi
  done <<<"$changed"
done < <(find crates/cli/tests -name '*.rs' | sort)
echo "New or changed since $1: $((passed + failed)) tests. $failed of them fail with it, and $passed pass."
