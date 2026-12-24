#!/bin/bash
# run.sh <unpacked-extensions-dir> <out-dir> <page-url>: probe every extension at once (each one is its own app).
H="$(cd "$(dirname "$0")" && pwd)"; mkdir -p "$2"; rm -f "$2"/*
for e in control ubol darkreader bitwarden violentmonkey sponsorblock ublock; do
  d="$1/$e"; [ $e = control ] && d="$H/control"; [ $e = ublock ] && d="$1/ublock/uBlock0.chromium"
  "$BIN/disclaim" "$BIN/extprobe" "$d" "$3" 10 > "$2/$e.json" 2> "$2/$e.err" & done
for i in $(seq 1 26); do sleep 2; pgrep -x extprobe > /dev/null || break; done; pkill -x extprobe; true
