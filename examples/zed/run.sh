#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=d86112499f2eb84b38d7641587cae3d9a2126b10 https://github.com/zed-industries/zed code
git -C code sparse-checkout set crates/collab
dbtype-lint --verbose --migrations code/crates/collab/migrations --rust code/crates/collab
