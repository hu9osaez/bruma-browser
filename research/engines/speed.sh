#!/bin/bash
# speed.sh <reps> <suite> <out.jsonl> <limit_s> [engines] [query]: one engine after the other.
cd "$(dirname "$0")" || exit 1
for r in $(seq 1 "$1"); do for e in ${5:-webkit bruma chromium ardia servo ladybird hemoglobin}; do
  node speed.mjs "$e" "$2" "$4" "$6" >> "$3" 2>> "$3.err" || echo "fail $e rep $r" >> "$3.err"
done; done
echo done >> "$3.err"
