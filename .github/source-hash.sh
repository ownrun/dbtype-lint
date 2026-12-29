#!/bin/sh
# One hash for all that the linter is built from. A release keeps it next to its binaries, and the
# action only takes these if its own source has the same hash.
cd "$(dirname "$0")/.." || exit
find Cargo.toml Cargo.lock src -type f | LC_ALL=C sort | xargs sha256sum | sha256sum | cut -d ' ' -f 1
