#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=de0a2c0d270a0005d03161094267216fb41600fd https://github.com/procrastinate-org/procrastinate code
git -C code sparse-checkout set procrastinate
dbtype-lint --verbose --known known.txt --sql code/procrastinate/sql/schema.sql --python code/procrastinate
