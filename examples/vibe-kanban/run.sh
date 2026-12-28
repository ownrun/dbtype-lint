#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=09576b3e6589abe3ee11d090fc1abd506bc39272 https://github.com/BloopAI/vibe-kanban code
git -C code sparse-checkout set crates/db crates/remote
dbtype-lint --verbose --database sqlite --migrations code/crates/db/migrations \
  --rust code/crates/db || true
dbtype-lint --verbose --migrations code/crates/remote/migrations --rust code/crates/remote
