#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=967a1c785fe1afd841329199d1ac460645185caf https://github.com/dani-garcia/vaultwarden code
git -C code sparse-checkout set migrations src/db
dbtype-lint --verbose --migrations code/migrations/postgresql --rust code/src || true
dbtype-lint --verbose --database sqlite --migrations code/migrations/sqlite --rust code/src || true
dbtype-lint --verbose --database mysql --migrations code/migrations/mysql --rust code/src
