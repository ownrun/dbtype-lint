#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=a1c8ecc45c11d4f261c999c5cee0432ab4c13269 https://github.com/rust-lang/docs.rs code
git -C code sparse-checkout set crates/lib
dbtype-lint --verbose --migrations code/crates/lib/docs_rs_database/migrations \
  --rust code/crates/lib
