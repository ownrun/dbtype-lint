#!/usr/bin/env bash
# Run the linter on public projects, each at a fixed commit, and compare the result with result.txt.
# Usage: projects/check.sh [NAME...]
# It downloads only the folders that it reads, to target/projects. It never runs code from there.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD
cargo build --release --locked --quiet
export GIT_TERMINAL_PROMPT=0 GIT_LFS_SKIP_SMUDGE=1

check() {
  local name=$1 repository commit sql rust known=()
  # shellcheck source=/dev/null # It sets the four variables.
  source "projects/$name/project.sh" || return
  local folder=$root/target/projects/$name
  local git=(git -C "$folder" -c core.hooksPath=/dev/null -c core.symlinks=false)
  if [ "$("${git[@]}" rev-parse HEAD 2>/dev/null)" != "$commit" ]; then
    rm -rf "$folder"
    git init --quiet "$folder" &&
      "${git[@]}" remote add origin "https://github.com/$repository" &&
      "${git[@]}" sparse-checkout set --no-cone "${sql[@]/#//}" "${rust[@]/#//}" &&
      "${git[@]}" fetch --quiet --depth 1 --filter=blob:none origin "$commit" &&
      "${git[@]}" checkout --quiet --detach "$commit" || return
  fi
  if [ -f "projects/$name/known.txt" ]; then
    known=(--known "$root/projects/$name/known.txt")
  fi
  # A finding gives the exit code 1. The code of the project stays out of the result.
  (cd "$folder" && "$root/target/release/dbtype-lint" --verbose \
    --sql "${sql[@]}" --rust "${rust[@]}" ${known[@]+"${known[@]}"} || true) |
    grep -E '^([a-z ]+: |  = |[0-9]+ match)' >"$folder.txt"
  if diff -u "projects/$name/result.txt" "$folder.txt"; then
    echo "ok: $name: $(tail -n 1 "$folder.txt")"
  else
    echo "changed: $name. If the new result is right, copy target/projects/$name.txt to projects/$name/result.txt"
    return 1
  fi
}

if [ $# -eq 0 ]; then
  for folder in projects/*/; do set -- "$@" "$(basename "$folder")"; done
fi
failed=0
for name in "$@"; do (check "$name") || failed=1; done
exit "$failed"
