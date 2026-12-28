#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=cfbdbdcc4a6308425c91e70d30fca332f1bdd530 https://github.com/openai/codex code
git -C code sparse-checkout set codex-rs/state codex-rs/protocol/src
dbtype-lint --verbose --database sqlite --migrations code/codex-rs/state/migrations \
  --rust code/codex-rs
