#!/bin/bash
# run.sh <reps> <out.jsonl>: round-robin over browsers, one at a time, so slow drift hits all of them equally.
here="$(dirname "$0")"; failed=0
for r in $(seq 1 "$1"); do for b in webkit chrome cef servo brave; do node "$here/tabs.mjs" $b 1,10,30 8 8 >> "$2" 2>> "$2.err" || { echo "fail $b rep $r" >> "$2.err"; failed=1; }; done; done
echo done >> "$2.err"; exit $failed
