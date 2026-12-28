#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=179bf8ae5a11be0d73b48a6e0f3a185a56659b93 https://github.com/scryer-media/scryer code
migrations=crates/scryer/src/db/postgres/migrations
git -C code sparse-checkout set $migrations crates/scryer-domain/src crates/scryer-application/src
# No later migration changes these tables.
dbtype-lint --verbose --database sqlite --known known.txt \
  --sql code/$migrations/0178_api_keys.sql code/$migrations/0369_bad_file_reports.sql \
  code/$migrations/0382_title_artworks.sql \
  --rust code/crates/scryer-domain code/crates/scryer-application
