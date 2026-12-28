#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=9822009f4e66348d0fb9dfeee116f7a8a854ce2e https://github.com/mattermost/mattermost code
git -C code sparse-checkout set server/channels/db/migrations/postgres server/public/model
dbtype-lint --verbose --migrations code/server/channels/db/migrations/postgres \
  --go code/server/public/model
