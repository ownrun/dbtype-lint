#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=5db2329e45a65caec84ddfcb945252777802d5b7 https://github.com/eosphoros-ai/DB-GPT code
git -C code sparse-checkout set assets/schema packages/dbgpt-serve/src packages/dbgpt-app/src packages/dbgpt-core/src/dbgpt/storage
dbtype-lint --verbose --database mysql --sql code/assets/schema/dbgpt.sql --python code/packages
