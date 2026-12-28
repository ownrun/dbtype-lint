#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=87d160c61b11ae6d30ecb61e2c967ffbc7674b15 https://github.com/lakekeeper/lakekeeper code
git -C code sparse-checkout set crates/lakekeeper-storage-postgres/migrations crates/lakekeeper-storage-postgres/src
dbtype-lint --verbose --migrations code/crates/lakekeeper-storage-postgres/migrations \
  --rust code/crates/lakekeeper-storage-postgres
