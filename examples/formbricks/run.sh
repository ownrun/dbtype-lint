#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=55dc188a11c220ae7c99dbba8da8f89db674bbe8 https://github.com/formbricks/formbricks code
git -C code sparse-checkout set packages/database
dbtype-lint --verbose --migrations code/packages/database/migration --typescript code/packages
