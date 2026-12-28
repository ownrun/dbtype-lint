#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=d2a2cf1e3dab68951c0d6ef444a26d6eae571142 https://github.com/Brain-up/brn code
git -C code sparse-checkout set src/main
dbtype-lint --verbose --migrations code/src/main/resources/db/migration --kotlin code/src/main
