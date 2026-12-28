#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=7287d8448e9b50ce04d567e9e1349ec8c39cdde8 https://github.com/apache/polaris code
git -C code sparse-checkout set persistence/relational-jdbc/src/main
dbtype-lint --verbose \
  --sql code/persistence/relational-jdbc/src/main/resources/postgres/schema.sql \
  --java code/persistence
