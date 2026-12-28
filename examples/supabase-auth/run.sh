#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=bd9b93fdcfbe698e85298c3d2ffd4b108d7cecaa https://github.com/supabase/auth code
git -C code sparse-checkout set migrations internal/models
dbtype-lint --verbose --migrations code/migrations --go code/internal
