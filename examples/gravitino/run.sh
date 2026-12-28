#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=b21de044f9d998b02b562ace3bd032763d0cd5de https://github.com/apache/gravitino code
git -C code sparse-checkout set scripts core/src/main
dbtype-lint --verbose --sql code/scripts/postgresql/schema-2.0.0-postgresql.sql --java code/core
