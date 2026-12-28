#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=eeb38a1a84eb17f5770ce51f77663413c9e4ecc3 https://github.com/hashicorp/boundary code
git -C code sparse-checkout set internal
dbtype-lint --verbose --migrations code/internal/db/schema/migrations/oss/postgres \
  --go code/internal
