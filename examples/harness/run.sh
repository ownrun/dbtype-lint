#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=7c6aa608ff945832f76d67348c534b35a4bcab1e https://github.com/harness/harness code
git -C code sparse-checkout set app/store types
dbtype-lint --verbose --migrations code/app/store/database/migrate/postgres \
  --go code/app code/types
