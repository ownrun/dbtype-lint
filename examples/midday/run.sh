#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=51587319f26a0ffaa9dfccab1920373cb65689b7 https://github.com/midday-ai/midday code
git -C code sparse-checkout set packages/db
dbtype-lint --verbose --migrations code/packages/db/migrations --typescript code/packages
