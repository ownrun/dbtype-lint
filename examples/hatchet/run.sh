#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=c37f2426f1b28173e7a7c3126c0d7ea5ba4ced9a https://github.com/hatchet-dev/hatchet code
git -C code sparse-checkout set sql/schema pkg/repository
dbtype-lint --verbose --sql code/sql/schema --go code/pkg
