#!/bin/bash
# run.sh <unpacked-extensions-dir> <out-dir> <page-url>: probe every extension at once (each one is its own app).
H="$(cd "$(dirname "$0")" && pwd)"; mkdir -p "$2"
for e in control ubol darkreader bitwarden violentmonkey sponsorblock ublock; do
  rm -f "$2/$e.json" "$2/$e.err"
  d="$1/$e"; [ $e = control ] && d="$H/control"; [ $e = ublock ] && d="$1/ublock/uBlock0.chromium"
  "$BIN/disclaim" "$BIN/extprobe" "$d" "$3" 10 > "$2/$e.json" 2> "$2/$e.err" & pids+=($!); names+=($e); done
for i in $(seq 1 26); do sleep 2; kill -0 "${pids[@]}" 2> /dev/null || break; done; kill "${pids[@]}" 2> /dev/null
for i in "${!pids[@]}"; do wait "${pids[$i]}" || { echo "${names[$i]} failed" >&2; failed=1; }; done; exit ${failed:-0}
