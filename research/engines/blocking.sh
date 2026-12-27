#!/bin/bash
# blocking.sh <rounds> <out.jsonl>: the six news pages in Bruma with its lists, in Bruma that also suspends early, and in Ardia
# with the blocker that it brings. The order turns each round, so that none always goes first.
cd "$(dirname "$0")" || exit 1
order=(bruma-blocking ardia bruma-soon)
for r in $(seq 0 $(($1 - 1))); do for n in 0 1 2; do
  node web.mjs "${order[$(((r + n) % 3))]}" news >> "$2" 2>> "$2.err"
done; done
