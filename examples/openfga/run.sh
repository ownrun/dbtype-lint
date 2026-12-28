#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=aba82634ceb31e8bde33b9a07c4f176b37290e7d https://github.com/openfga/openfga code
git -C code sparse-checkout set assets/migrations pkg/storage
dbtype-lint --verbose --database sqlite --migrations code/assets/migrations/sqlite --go code/pkg || true
dbtype-lint --verbose --database mysql --migrations code/assets/migrations/mysql --go code/pkg
