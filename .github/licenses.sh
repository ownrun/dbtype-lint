#!/usr/bin/env bash
# The licenses of all that is in the binary for this target. They ask to be passed on with it.
set -eo pipefail
cd "$(dirname "$0")/.."
vendor=$(mktemp -d)
cargo vendor --locked --quiet --versioned-dirs "$vendor" > /dev/null
cargo tree --locked --target "$1" --edges normal --prefix none --no-dedupe --format '{p} {l} {r}' |
  grep -v '^dbtype-lint ' | sort -u | while read -r name version rest; do
    printf '\n=== %s %s %s\n\n' "$name" "$version" "$rest"
    # Some packages come without the text, so it is kept here.
    files=$(find "$vendor/$name-${version#v}" -type f \
      \( -iname 'licen[sc]e*' -o -iname 'notice*' -o -iname 'copying*' \) | sort)
    [ -n "$files" ] || files=.github/licenses/$name
    [ -f "${files%%$'\n'*}" ] || { echo "$name has no license text, add it to .github/licenses" >&2; exit 1; }
    while read -r file; do cat "$file"; done <<< "$files"
  done
rm -r "$vendor"
