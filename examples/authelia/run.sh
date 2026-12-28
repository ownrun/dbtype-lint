#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=3654f4d3f93d7fbe1fdeae50bdc7bda54abd7002 https://github.com/authelia/authelia code
git -C code sparse-checkout set internal/storage internal/model
dbtype-lint --verbose --database sqlite --migrations code/internal/storage/migrations/sqlite \
  --go code/internal || true
dbtype-lint --verbose --database mysql --migrations code/internal/storage/migrations/mysql \
  --go code/internal
