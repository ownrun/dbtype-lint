#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=86ffb37d05f4bcc6763c62956ba04a0cbd5a3fa4 https://github.com/conductor-oss/conductor code
git -C code sparse-checkout set postgres-persistence/src/main common/src/main
dbtype-lint --verbose \
  --migrations code/postgres-persistence/src/main/resources/db/migration_postgres \
  --java code/postgres-persistence code/common
