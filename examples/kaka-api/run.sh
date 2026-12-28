#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=9020e8b724e84808dc594418533a9635ea8dc7c6 https://github.com/navikt/kaka-api code
git -C code sparse-checkout set src/main
dbtype-lint --verbose --migrations code/src/main/resources/db/migration --kotlin code/src/main
