#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=95e7e9d6ed25a0dc2b98c9ed6b6631310a96436d https://github.com/coder/coder code
git -C code sparse-checkout set coderd/database codersdk
dbtype-lint --verbose --sql code/coderd/database/dump.sql --go code/coderd/database code/codersdk
