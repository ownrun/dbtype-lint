#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=f690151d3f262c97305f87ddf141c6c39699b21e https://github.com/hoppscotch/hoppscotch code
git -C code sparse-checkout set packages/hoppscotch-backend/prisma packages/hoppscotch-backend/src
dbtype-lint --verbose --migrations code/packages/hoppscotch-backend/prisma/migrations \
  --typescript code/packages/hoppscotch-backend
