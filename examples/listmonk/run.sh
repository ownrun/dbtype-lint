#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=09235d43331704aaa913bbbd892bd5e49b5d39fc https://github.com/knadh/listmonk code
git -C code sparse-checkout set models internal queries
dbtype-lint --verbose --sql code/schema.sql --go code/models code/internal
