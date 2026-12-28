#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=ad77854233587b3328d6f2f7f0265ad7b9b5a7e2 https://github.com/openstatusHQ/openstatus code
git -C code sparse-checkout set packages/db
dbtype-lint --verbose --database sqlite --migrations code/packages/db/drizzle \
  --typescript code/packages/db/src
