#!/bin/bash
# tabs.sh <reps> <out.jsonl> <counts> [engines]: one engine after the other, so that a slow change of the computer reaches all of them.
cd "$(dirname "$0")" || exit 1
for r in $(seq 1 "$1"); do for e in ${4:-webkit bruma chromium ardia servo ladybird hemoglobin}; do
  node tabs.mjs "$e" "$3" >> "$2" 2>> "$2.err" || echo "fail $e rep $r" >> "$2.err"
done; done
echo done >> "$2.err"
