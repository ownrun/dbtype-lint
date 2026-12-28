#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=d1603176233d7fcb8c23177930d548de17608e00 https://github.com/usememos/memos code
git -C code sparse-checkout set store
dbtype-lint --verbose --database sqlite --sql code/store/migration/sqlite/LATEST.sql \
  --go code/store || true
dbtype-lint --verbose --database mysql --sql code/store/migration/mysql/LATEST.sql --go code/store
