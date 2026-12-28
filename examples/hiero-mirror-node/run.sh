#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=51138ad60347b5e2d8eccf0a87e604306d1f7793 https://github.com/hiero-ledger/hiero-mirror-node code
git -C code sparse-checkout set importer/src/main common/src/main
dbtype-lint --verbose --known known.txt \
  --migrations code/importer/src/main/resources/db/migration/v2 --java code/common code/importer
