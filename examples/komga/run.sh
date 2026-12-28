#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=83356fe962fa6f238ffd1291a963471cfb823ee9 https://github.com/gotson/komga code
git -C code sparse-checkout set komga/src/flyway/resources komga/src/main/kotlin
dbtype-lint --verbose --database sqlite \
  --migrations code/komga/src/flyway/resources/db/migration/sqlite --kotlin code/komga/src/main
