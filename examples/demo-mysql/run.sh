#!/bin/sh
cd "$(dirname "$0")" || exit
dbtype-lint --verbose --database mysql --sql schema.sql --rust src
