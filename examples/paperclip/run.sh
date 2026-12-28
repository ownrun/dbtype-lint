#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=4a67f6e1722f4f0164be7db0c9368127c52665e7 https://github.com/paperclipai/paperclip code
git -C code sparse-checkout set packages/db packages/shared
dbtype-lint --verbose --migrations code/packages/db/src/migrations --typescript code/packages
