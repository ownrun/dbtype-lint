#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=43c522f871e8402fd643b90035c83b51c0bbdda0 https://github.com/langfuse/langfuse code
git -C code sparse-checkout set packages/shared/prisma packages/shared/src
dbtype-lint --verbose --migrations code/packages/shared/prisma/migrations \
  --typescript code/packages/shared
