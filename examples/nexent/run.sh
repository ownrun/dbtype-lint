#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=a8dbb8d5d14fce64c741b0ce77cb8474bc35feb6 https://github.com/ModelEngine-Group/nexent code
git -C code sparse-checkout set deploy/sql infrastructure backend
dbtype-lint --verbose --migrations code/deploy/sql --python code/infrastructure code/backend
