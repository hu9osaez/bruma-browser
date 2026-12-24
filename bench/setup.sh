#!/bin/bash
# setup.sh: compile the two measuring tools and fetch the benchmark pages into build/. Safe to run again.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p build
cc -O2 -o build/memtree bench/memtree.c
cc -O2 -o build/disclaim bench/disclaim.c

commit=a9ba16a2e6536c0d0aa44d3af271154d96ba12d0
if [ "$(git -C build/speedometer rev-parse HEAD 2>/dev/null)" != "$commit" ]; then
  git init -q build/speedometer
  cd build/speedometer
  git remote add origin https://github.com/WebKit/Speedometer 2>/dev/null || true
  git sparse-checkout set --no-cone /resources/ /suites/resources/ '/suites/newssite/*/dist/' /suites/charts/dist/ /suites/editors/dist/ \
    /suites/react-stockcharts/build/ '/suites/todomvc/architecture-examples/*-complex/dist/'
  git fetch -q --depth 1 --filter=blob:none origin "$commit"
  git checkout -q FETCH_HEAD
fi
