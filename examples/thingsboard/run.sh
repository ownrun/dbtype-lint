#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=1f9a71481f4bc1e8af94fb4bacb4f5839d538e76 https://github.com/thingsboard/thingsboard code
git -C code sparse-checkout set dao/src/main common/data/src/main
dbtype-lint --verbose --sql code/dao/src/main/resources/sql/schema-entities.sql \
  --java code/dao code/common
