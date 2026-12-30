#!/bin/bash
# fill.sh <suite> <out.jsonl> <wanted> [engines]: repeats, by turns, what a covered window spoiled, until each engine has that many good runs.
cd "$(dirname "$0")" || exit 1
# The last turn only counts. The archived files have a space after each colon.
for try in $(seq 1 13); do missing=0
  for e in ${4:-webkit bruma chromium ardia servo ladybird}; do
    have=$(grep -E "\"engine\": ?\"$e\"" "$2" | grep -E '"finished": ?true' | grep -Evc '"seen": ?0,')
    [ "$have" -ge "$3" ] && continue; missing=1; [ "$try" = 13 ] && { echo "$e has $have good runs of $3" >&2; continue; }
    query=""; [ "$e$1" = servojetstream ] && query="&testExcludeList=transformersjs-bert-wasm"
    node speed.mjs "$e" "$1" 400 "$query" >> "$2" 2>> "$2.err"
  done; [ $missing = 0 ] && exit 0
done; exit 1
