#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=1f4e20a45939f56f0a3f42a7aa43b4cb6a00606a https://github.com/nautechsystems/nautilus_trader code
git -C code sparse-checkout set schema/sql crates/model/src
dbtype-lint --verbose --sql code/schema/sql/types.sql --rust code/crates/model
