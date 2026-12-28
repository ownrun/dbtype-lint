#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=ff12b65e88e52fd021ab318b9953db00723e1ab9 https://github.com/kestra-io/kestra code
git -C code sparse-checkout set core/src/main/java/io/kestra/core/models \
  jdbc-postgres/src/main/resources/migrations jdbc-mysql/src/main/resources/migrations
postgres=code/jdbc-postgres/src/main/resources/migrations
mysql=code/jdbc-mysql/src/main/resources/migrations
dbtype-lint --verbose --java code/core \
  --migrations $postgres/baseline-postgres.sql $postgres/2.1.06-pausing-state-postgres.sql || true
dbtype-lint --verbose --database mysql --known known.txt --java code/core \
  --migrations $mysql/baseline-mysql.sql $mysql/2.1.06-pausing-state-mysql.sql
