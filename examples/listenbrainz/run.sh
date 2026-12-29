#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=7b53610b1d4683547acabc62518a262fdb3cc1a3 https://github.com/metabrainz/listenbrainz-server code
git -C code sparse-checkout set admin/sql admin/listens listenbrainz data
dbtype-lint --verbose --known known.txt \
  --sql code/admin/sql/create_types.sql code/admin/sql/create_tables.sql code/admin/sql/create_primary_keys.sql \
  code/admin/sql/create_indexes.sql code/admin/listens/create_types.sql code/admin/listens/create_tables.sql \
  code/admin/listens/create_primary_keys.sql code/admin/listens/create_indexes.sql \
  --python code/listenbrainz code/data
