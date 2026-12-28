#!/bin/sh
# Runs the migrations in real databases and writes down the schema that they give.
# Usage: PGHOST=<socket folder> PGUSER=<user> MYSQL_SOCKET=<socket> ./run.sh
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
