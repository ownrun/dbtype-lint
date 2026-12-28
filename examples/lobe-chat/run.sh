#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=6062724d864770831e4483dfe8bbf34b7bc3a37b https://github.com/lobehub/lobe-chat code
git -C code sparse-checkout set packages/database packages/types
dbtype-lint --verbose --migrations code/packages/database/migrations --typescript code/packages
