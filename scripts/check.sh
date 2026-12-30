#!/usr/bin/env bash
# Runs the checks that CI runs, then the tests on real sequences if STAR_LINE_TEST_DATA names a folder
# with some. Prints one line for each check, with how long it took, the values of trails, joins and sky models in real
# nights that only just passed, and the output of those that fail. The last line says whether everything passed.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1

output=$(mktemp)
real=$(mktemp) # what all tests on real sequences said
trap 'rm -f "$output" "$real"' EXIT
failed=0
skipped=""

check() { # its name, then the command
  local name=$1 started=$SECONDS
  shift
  if "$@" >"$output" 2>&1; then
    echo "passed   $name ($((SECONDS - started)) s)"
    sed -n 's/^only just: /         only just: /p' "$output"
  else
    echo "FAILED   $name ($((SECONDS - started)) s)"
    sed 's/^/    /' "$output"
    failed=$((failed + 1))
  fi
}

skip() { # its name, then the reason
  echo "skipped  $1: $2"
  skipped="$skipped Skipped: $1."
}

in_page() { # an npm command
  (cd crates/app/page && npm "$@")
}

real_sequences() { # which tests
  cargo test --locked -p star-line-cli --test real_sequences -- --nocapture "$@" || return 1
  if grep -q '^running 0 tests' "$output"; then
    echo "there is no test like $*"
    return 1
  fi
}

check_real_sequences() { # a name for them, then which tests
  check "$1" real_sequences "${@:2}"
  cat "$output" >>"$real"
}

check "formatting" cargo fmt --check
check "all colours tested" scripts/one-colour.sh
# The browser tests also build the page, and the window can't be compiled without it.
check "page packages" in_page ci --no-audit --no-fund
check "page types" in_page run types
check "page in browsers" in_page test
check "code warnings" cargo clippy --workspace --all-targets --locked -- -D warnings
# The window's tests run early and fail when nobody can see the screen. The others still have to run then.
check "tests" env -u STAR_LINE_TEST_DATA cargo test --workspace --locked --no-fail-fast -- --show-output
if grep -q '^skipped: .*graphics card' "$output"; then
  skip "graphics card" "there is none that can be used"
fi
if grep -q '^skipped: the window' "$output"; then
  skip "window" "there is no screen to open it on"
fi
if [[ -n ${STAR_LINE_TEST_DATA:-} ]]; then
  # The quickest first: it finds a lot.
  quick=no_light_is_lost_from_real_raw_sequences
  trails=no_trail_of_the_plain_stack_is_missing
  check_real_sequences "real sequences, a few frames" --exact $quick
  check_real_sequences "real sequences, all trails" --exact $trails
  check_real_sequences "real sequences, the rest" --skip $quick --skip $trails
  if missing=$(grep -m 1 '^skipped: ' "$real"); then
    skip "some real sequences" "${missing#skipped: }"
  fi
  if ! grep -q '^tested ' "$real"; then
    echo "FAILED   real sequences: there are none in $STAR_LINE_TEST_DATA"
    failed=$((failed + 1))
  fi
else
  skip "real sequences" "STAR_LINE_TEST_DATA isn't set"
fi

if ((failed)); then
  echo "NOT OK: $failed failed.$skipped"
  exit 1
fi
echo "All checks passed.$skipped"
