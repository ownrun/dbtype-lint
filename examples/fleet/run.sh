#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=da8d8fd04432d21eb16f6eab60aba40b32848de0 https://github.com/fleetdm/fleet code
git -C code sparse-checkout set server/datastore/mysql server/fleet
dbtype-lint --verbose --database mysql --sql code/server/datastore/mysql/schema.sql \
  --go code/server/fleet
