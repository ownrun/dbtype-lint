#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=a9950dad63153f8bfbfcd7509b72ebd3753a43ec https://github.com/screenpipe/screenpipe code
git -C code sparse-checkout set crates/screenpipe-db
dbtype-lint --verbose --database sqlite --migrations code/crates/screenpipe-db/src/migrations \
  --rust code/crates/screenpipe-db
