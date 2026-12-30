#!/bin/bash
# setup.sh: compile the measuring tools and fetch the pinned test data into build/. Safe to run again.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p build
cc -O2 -o build/memtree bench/memtree.c
cc -O2 -o build/disclaim bench/disclaim.c
cc -O2 -o build/reads bench/reads.c -lsandbox

# fetch <folder> <repository> <commit> <path>...
fetch() (
  dir=build/$1 commit=$3
  [ "$(git -C "$dir" rev-parse HEAD 2>/dev/null)" = "$commit" ] && exit
  git init -q "$dir"
  cd "$dir"
  git remote add origin "https://github.com/$2" 2>/dev/null || true
  git sparse-checkout set --no-cone "${@:4}"
  git fetch -q --depth 1 --filter=blob:none origin "$commit"
  git checkout -q FETCH_HEAD
)
fetch speedometer WebKit/Speedometer a9ba16a2e6536c0d0aa44d3af271154d96ba12d0 \
  /resources/ /suites/resources/ '/suites/newssite/*/dist/' /suites/charts/dist/ /suites/editors/dist/ \
  /suites/react-stockcharts/build/ '/suites/todomvc/architecture-examples/*-complex/dist/' &
fetch adblock-rust brave/adblock-rust e164df59a751c48e598aad5dd55f31dc5235c144 /data/requests.json /data/easylist.to/easylist/ &
wait %1
wait %2
