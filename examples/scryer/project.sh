repository=scryer-media/scryer
commit=179bf8ae5a11be0d73b48a6e0f3a185a56659b93
# No later migration changes these tables.
migrations=crates/scryer/src/db/postgres/migrations
sql=(
  "$migrations/0178_api_keys.sql"
  "$migrations/0369_bad_file_reports.sql"
  "$migrations/0382_title_artworks.sql"
)
rust=(crates/scryer-domain/src crates/scryer-application/src)
