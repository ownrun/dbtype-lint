#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=8b410771165cbd78fd6f274f4967228e9bcf330e https://github.com/windmill-labs/windmill code
git -C code sparse-checkout set backend/migrations backend/windmill-common/src
dbtype-lint --verbose --sql code/backend/migrations/20250717135503_assets_refactor.up.sql \
  --rust code/backend/windmill-common
