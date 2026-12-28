#!/bin/sh
cd "$(dirname "$0")" || exit
dbtype-lint --verbose --database sqlite --migrations migrations --rust src
