#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=4a92838790a8d4ae1d28913644c925d10d27b3bd https://github.com/atuinsh/atuin code
git -C code sparse-checkout set crates/atuin-server/src crates/atuin-client
dbtype-lint --verbose --migrations code/crates/atuin-server/src/db/postgres/migrations \
  --rust code/crates/atuin-server || true
dbtype-lint --verbose --database sqlite --migrations code/crates/atuin-client/migrations \
  --rust code/crates/atuin-client
