#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=3d5633b060526deb3c357ed5158a7518b1004c45 https://github.com/temporalio/temporal code
git -C code sparse-checkout set schema common/persistence/sql
dbtype-lint --verbose --sql code/schema/postgresql/v12/temporal/schema.sql --go code/common || true
dbtype-lint --verbose --database mysql --sql code/schema/mysql/v8/temporal/schema.sql \
  --go code/common
