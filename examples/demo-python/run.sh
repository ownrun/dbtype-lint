#!/bin/sh
cd "$(dirname "$0")" || exit
dbtype-lint --verbose --sql schema.sql --python src
