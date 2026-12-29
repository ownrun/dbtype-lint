#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=62dc7c9ce427ea65c2fe190432df242ec5de0e10 https://github.com/ModelEngine-Group/DataMate code
git -C code sparse-checkout set scripts/db runtime/datamate-python/app
dbtype-lint --verbose --sql code/scripts/db --python code/runtime/datamate-python/app
