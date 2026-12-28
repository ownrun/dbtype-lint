#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=c265be6244323e69d71c3cb36c9600f4182c56fd https://github.com/homarr-labs/homarr code
git -C code sparse-checkout set packages/db packages/definitions
dbtype-lint --verbose --database sqlite --migrations code/packages/db/migrations/sqlite \
  --typescript code/packages
