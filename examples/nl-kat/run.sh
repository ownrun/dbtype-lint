#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=80730513ede574737f985ddafcb4176d4926daf6 https://github.com/SSC-ICT-Innovatie/nl-kat-coordination code
git -C code sparse-checkout set rocky
dbtype-lint --verbose --migrations code/rocky/export_migrations --python code/rocky
