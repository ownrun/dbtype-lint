#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=33ff850594f22d5bb0303c45cc9a5be500c6e039 https://github.com/triggerdotdev/trigger.dev code
git -C code sparse-checkout set internal-packages/database
dbtype-lint --verbose --migrations code/internal-packages/database/prisma/migrations \
  --typescript code/internal-packages/database
