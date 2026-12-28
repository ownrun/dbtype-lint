#!/bin/sh
set -e
cd "$(dirname "$0")"
[ -d code ] || git -c advice.detachedHead=false clone --quiet --depth 1 --filter=blob:none --sparse \
  --revision=f1f870cf74524b276a677c8300a9b7dbf4a11e4b https://github.com/DependencyTrack/dependency-track code
git -C code sparse-checkout set migration/src/main apiserver/src/main notification
dbtype-lint --verbose --migrations code/migration/src/main/resources/org/dependencytrack/migration \
  --java code
