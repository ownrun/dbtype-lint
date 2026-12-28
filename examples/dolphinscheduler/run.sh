#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=3d35a83373d30f2a1d37098057263c6a9e223aca https://github.com/apache/dolphinscheduler code
git -C code sparse-checkout set dolphinscheduler-dao/src/main dolphinscheduler-common/src/main
dbtype-lint --verbose \
  --sql code/dolphinscheduler-dao/src/main/resources/sql/dolphinscheduler_postgresql.sql \
  --java code/dolphinscheduler-dao code/dolphinscheduler-common || true
dbtype-lint --verbose --database mysql \
  --sql code/dolphinscheduler-dao/src/main/resources/sql/dolphinscheduler_mysql.sql \
  --java code/dolphinscheduler-dao code/dolphinscheduler-common
