#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=4121fc4d5608221d876fa6157750de69e6218ee0 https://github.com/LemmyNet/lemmy code
git -C code sparse-checkout set migrations crates/db_schema/src
dbtype-lint --verbose --known known.txt --migrations code/migrations --rust code/crates/db_schema
