#!/bin/sh
cd "$(dirname "$0")" || exit
dbtype-lint --verbose --sql schema.sql --rust src --known known.txt
