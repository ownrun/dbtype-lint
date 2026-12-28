#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=21b29048d7bcf6b94f9f482f2d0fd05efadfd19f https://github.com/TabbyML/tabby code
git -C code sparse-checkout set ee/tabby-db ee/tabby-schema/src
dbtype-lint --verbose --database sqlite --migrations code/ee/tabby-db/migrations \
  --rust code/ee/tabby-db code/ee/tabby-schema
