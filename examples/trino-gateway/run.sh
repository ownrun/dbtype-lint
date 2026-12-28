#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=d6b81cf3082269cde27b299cbe0f90abb9d7b102 https://github.com/trinodb/trino-gateway code
git -C code sparse-checkout set gateway-ha/src/main
dbtype-lint --verbose --migrations code/gateway-ha/src/main/resources/postgresql \
  --java code/gateway-ha
