#!/usr/bin/env bash
# Lists the tests that look at a single colour of a picture. A fault in another colour goes unnoticed there: compare all
# three, such as with `(0..3).all(|colour| ...)`. Where one is enough, say why on the line above:
#
#   // one colour: <why>
set -euo pipefail
cd "$(dirname "$0")/.."

# With Perl, because awk and grep understand patterns differently on macOS and Linux. This knows the usual ways to pick a
# colour, not all of them.
# Through xargs, because find on Linux takes every {} in the Perl text for its own.
found=$(find crates/*/tests -name '*.rs' -print0 | xargs -0 perl -0777 -ne '
  BEGIN {
    $inside = qr/(?:[^()]|\((?:[^()]|\([^()]*\))*\))*/;
    $one = qr/
      \b(?:\w*light|\w*pixel|point|sky|land|glow)(?:\($inside\))?(?:\s*\??|\s*\.unwrap\(\))(?:\.0)?\[[012]\]  # light(x, y)[1]
      | (?:\.0|\.channels\(\)|[\w)]\[[^\[\]"]+\])\[[012]\]       # pixel.0[1], pixel.channels()[1], light[place][1]
      | \|(\w+)\|\s*\1\[[012]\]                                  # |light| light[1]
      | \[(?:[a-z]\w*,\s_,\s_|_,\s[a-z]\w*,\s_|_,\s_,\s[a-z]\w*)\]  # [_, green, _]
      | \[(?:_,\s)?[a-z]\w*,\s\.\.\](?=\s*(?:=|\|))              # let [red, ..] =
    /x;
  }
  while (/$one(?!\s*\.\w+\b(?!\())/g) {
    my ($from, $to) = ($-[0], $+[0]);
    my $before = substr($_, 0, $from);
    my $statement = ($before =~ /([^;{}]*)\z/)[0] . (substr($_, $from) =~ /\A([^;{}]*)/)[0];
    next if !grep { $statement !~ /\[$_\]/ } 0 .. 2;       # it looks at all three
    my $start = rindex($before, "\n") + 1;
    my ($line) = substr($_, $start) =~ /\A(.*)/;
    next if $line =~ m{^\s*//};
    my ($above) = substr($_, 0, $start) =~ m{((?:^[ \t]*//.*\n)*)\z}m;
    next if $above =~ m{// one colour: \S};
    my $number = 1 + ($before =~ tr/\n//);
    print "$ARGV:$number: $line\n" if !$seen{"$ARGV:$number"}++;
  }
')
if [[ -n $found ]]; then
  echo "$found"
  echo "These look at a single colour. Compare all three, or say why one is enough: // one colour: <why>"
  exit 1
fi
