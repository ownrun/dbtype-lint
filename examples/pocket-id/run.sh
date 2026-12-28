#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=dfa0452c7405072188c05b2a8bbacec5117a5e5a https://github.com/pocket-id/pocket-id code
git -C code sparse-checkout set backend/resources/migrations backend/internal/model
dbtype-lint --verbose --migrations code/backend/resources/migrations/postgres \
  --go code/backend/internal || true
dbtype-lint --verbose --database sqlite --migrations code/backend/resources/migrations/sqlite \
  --go code/backend/internal
