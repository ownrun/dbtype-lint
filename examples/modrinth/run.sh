#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=70c8d0c0d0a95925d6c6afafc113efe03872ab24 https://github.com/modrinth/code code
git -C code sparse-checkout set packages/app-lib/migrations packages/app-lib/src \
  apps/labrinth/migrations apps/labrinth/src
dbtype-lint --verbose --database sqlite --known known.txt \
  --sql code/packages/app-lib/migrations/20260819120000_instance-synced-options.sql --rust code/packages/app-lib || true
dbtype-lint --verbose --migrations code/apps/labrinth/migrations --rust code/apps/labrinth/src
