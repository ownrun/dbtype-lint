#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=4f93b0396331ec7fed7693b72c0ad4413b96cc04 https://github.com/alfio-event/alf.io code
git -C code sparse-checkout set src/main/resources/alfio/db/PGSQL src/main/java
dbtype-lint --verbose --migrations code/src/main/resources/alfio/db/PGSQL \
  --java code/src/main/java
