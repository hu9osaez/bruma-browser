#!/bin/bash
# fill.sh <suite> <out.jsonl> <wanted> [engines]: repeats, by turns, what a covered window spoiled, until each engine has that many good runs.
cd "$(dirname "$0")" || exit 1
for try in $(seq 1 12); do missing=0
  for e in ${4:-webkit bruma chromium ardia servo ladybird}; do
    have=$(grep "\"engine\":\"$e\"" "$2" | grep '"finished":true' | grep -vc '"seen":0,')
    [ "$have" -ge "$3" ] && continue; missing=1
    query=""; [ "$e$1" = servojetstream ] && query="&testExcludeList=transformersjs-bert-wasm"
    node speed.mjs "$e" "$1" 400 "$query" >> "$2" 2>> "$2.err"
  done; [ $missing = 0 ] && break
done
