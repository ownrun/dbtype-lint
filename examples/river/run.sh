#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=1a7aca988449088f5f0ee2d8377c46901ef1c272 https://github.com/riverqueue/river code
git -C code sparse-checkout set riverdriver rivertype internal
dbtype-lint --verbose --migrations code/riverdriver/riverpgxv5/migration/main \
  --go code/riverdriver code/rivertype
