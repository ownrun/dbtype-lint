#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=2fcdf43a9eaed60101f5bfb20c4d31edc4854aba https://github.com/ente-io/ente code
git -C code sparse-checkout set server/migrations server/ente server/pkg
dbtype-lint --verbose --migrations code/server/migrations --go code/server
