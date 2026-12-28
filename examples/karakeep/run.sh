#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=1ebfb1dc7dd39a05686309a36d3850162000c5b6 https://github.com/karakeep-app/karakeep code
git -C code sparse-checkout set packages/db packages/shared/types
dbtype-lint --verbose --database sqlite --migrations code/packages/db/drizzle \
  --typescript code/packages
