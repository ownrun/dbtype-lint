#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=60ddefc1dc40dade3f61bb3c4b4672cf091bbfe8 https://github.com/libretime/libretime code
git -C code sparse-checkout set api/libretime_api
dbtype-lint --verbose --maybe --sql code/api/libretime_api/legacy/migrations/sql/schema.sql --python code/api/libretime_api
