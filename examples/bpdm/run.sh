#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=2721e3edb0ba7e24204e7952e5a70d6e1c8f91f7 https://github.com/eclipse-tractusx/bpdm code
git -C code sparse-checkout set bpdm-pool/src/main bpdm-common/src/main
dbtype-lint --verbose --migrations code/bpdm-pool/src/main/resources/db/migration \
  --kotlin code/bpdm-pool code/bpdm-common
