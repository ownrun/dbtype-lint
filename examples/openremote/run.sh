#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=111b8927f1444a8e901e7d3de68e338929bc9859 https://github.com/openremote/core code
git -C code sparse-checkout set model/src/main manager/src/main
dbtype-lint --verbose \
  --migrations code/manager/src/main/resources/org/openremote/manager/setup/database \
  --java code/model code/manager
