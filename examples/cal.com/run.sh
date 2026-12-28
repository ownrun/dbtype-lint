#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=f54cedca20f59de526c432f06d26e26ecd71b9ee https://github.com/calcom/cal.com code
git -C code sparse-checkout set packages/prisma
dbtype-lint --verbose --migrations code/packages/prisma/migrations \
  --typescript code/packages/prisma
