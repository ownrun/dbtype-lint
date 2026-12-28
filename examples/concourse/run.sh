#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=52ba1eeff2b8ad69c0e337059e185276a074bd32 https://github.com/concourse/concourse code
git -C code sparse-checkout set atc
dbtype-lint --verbose --migrations code/atc/db/migration/migrations --go code/atc
