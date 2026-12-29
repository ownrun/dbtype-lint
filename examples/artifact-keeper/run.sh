#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=4c0117e555d72d2ea24d7b6cf7563640fcd4ce8b https://github.com/artifact-keeper/artifact-keeper code
git -C code sparse-checkout set backend/migrations backend/src
dbtype-lint --verbose --known known.txt \
  --sql code/backend/migrations/020_migration_tables.sql --rust code/backend/src/models/migration.rs || true
dbtype-lint --verbose --migrations code/backend/migrations --rust code/backend/src
