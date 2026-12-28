#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=08f71f57dac6a63fe0d5571aa8005a0099b85e5d https://github.com/CapSoftware/Cap code
git -C code sparse-checkout set packages/database
dbtype-lint --verbose --database mysql --migrations code/packages/database/migrations \
  --typescript code/packages
