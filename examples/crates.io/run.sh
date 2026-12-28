#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=18ce7c5c148b2719a4818378d3dc9ae680a829c0 https://github.com/rust-lang/crates.io code
git -C code sparse-checkout set migrations crates/crates_io_database/src src
dbtype-lint --verbose --migrations code/migrations --rust code/crates/crates_io_database code/src
