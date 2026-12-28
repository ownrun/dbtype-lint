#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=71b7be542490e6b7b342e4cf6873af592fbc1833 https://github.com/umami-software/umami code
git -C code sparse-checkout set prisma
dbtype-lint --verbose --migrations code/prisma/migrations --typescript code/prisma
