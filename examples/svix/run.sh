#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=6da2d93536231b8fcf7a3508d728b91b59cb8c0a https://github.com/svix/svix-webhooks code
git -C code sparse-checkout set server/svix-server/migrations server/svix-server/src
dbtype-lint --verbose --migrations code/server/svix-server/migrations \
  --rust code/server/svix-server
