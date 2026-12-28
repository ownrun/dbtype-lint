#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=1af80278910157ec04783552cfeafd2ce017fbad https://github.com/documenso/documenso code
git -C code sparse-checkout set packages/prisma
dbtype-lint --verbose --migrations code/packages/prisma/migrations \
  --typescript code/packages/prisma
