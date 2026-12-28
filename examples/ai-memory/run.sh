#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=f841531de92ff39e3cd8fb428bacf56b45ef4743 https://github.com/akitaonrails/ai-memory code
git -C code sparse-checkout set crates/ai-memory-store/migrations crates/ai-memory-core/src
dbtype-lint --verbose --database sqlite --known known.txt \
  --sql code/crates/ai-memory-store/migrations/V07__agent_kind_omp.sql --rust code/crates/ai-memory-core
