#!/bin/sh
# Runs the migrations in real databases and writes down the schema that they give.
# Usage: PGHOST=<socket folder> PGUSER=<user> MYSQL_SOCKET=<socket> MARIADB_SOCKET=<socket>
#   COCKROACH_URL=postgresql://root@127.0.0.1:26257/defaultdb ./run.sh
set -eu
cd "$(dirname "$0")"

psql -q -d postgres -c "DROP DATABASE IF EXISTS dbtype_lint_replayed" -c "CREATE DATABASE dbtype_lint_replayed"
psql -q -v ON_ERROR_STOP=1 -d dbtype_lint_replayed -f postgres/1.sql -f postgres/2.sql
pg_dump --schema-only --no-owner dbtype_lint_replayed | grep -v '^\\\|^-- Dumped' > postgres.sql

mysql="mysql --no-defaults -uroot --socket=$MYSQL_SOCKET"
$mysql -e "DROP DATABASE IF EXISTS dbtype_lint_replayed; CREATE DATABASE dbtype_lint_replayed"
for file in mysql/*.sql; do
  # The trigger has semicolons, so the client must not split the file there.
  sed 's/^END;$/END@@/; s/^CREATE TRIGGER/DELIMITER @@\n&/' "$file" | $mysql dbtype_lint_replayed
done
mysqldump --no-defaults -uroot --socket="$MYSQL_SOCKET" --no-data --skip-triggers --compact \
  --skip-comments dbtype_lint_replayed > mysql.sql

{ cat sqlite/*.sql; echo ".schema --nosys"; } | sqlite3 -bail :memory: |
  grep -v '^CREATE TABLE temp\.' > sqlite.sql

mariadb="mariadb --no-defaults -uroot --socket=$MARIADB_SOCKET"
$mariadb -e "DROP DATABASE IF EXISTS dbtype_lint_replayed; CREATE DATABASE dbtype_lint_replayed"
cat mariadb/*.sql | $mariadb dbtype_lint_replayed
mariadb-dump --no-defaults -uroot --socket="$MARIADB_SOCKET" --no-data --compact --skip-comments \
  dbtype_lint_replayed > mariadb.sql

psql -q "$COCKROACH_URL" -c "DROP DATABASE IF EXISTS dbtype_lint_replayed CASCADE" \
  -c "CREATE DATABASE dbtype_lint_replayed"
url="$(echo "$COCKROACH_URL" | sed 's|/[^/]*$|/dbtype_lint_replayed|')"
# One file at a time, a changed type can only be used in the next one.
for file in cockroach/*.sql; do psql -q -v ON_ERROR_STOP=1 "$url" -f "$file"; done
{ psql -At "$url" -c "SHOW CREATE ALL TYPES"; psql -At "$url" -c "SHOW CREATE ALL TABLES"; } > cockroach.sql
