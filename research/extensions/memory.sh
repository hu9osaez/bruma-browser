#!/bin/bash
# memory.sh <unpacked-extensions-dir> [seconds=9]: footprint of the same tiny app with each extension loaded, before any page.
# "control" is a do-nothing extension, so the difference with it is what each real one adds.
T=${2:-9}; H="$(cd "$(dirname "$0")" && pwd)"; export UA="Version/26.6 Safari/605.1.15"
for e in control ubol darkreader bitwarden sponsorblock; do
  d="$1/$e"; [ $e = control ] && d="$H/control"
  ( "$BIN/disclaim" "$BIN/extprobe" "$d" http://s01.localhost:8765/probe/index.html $((T + 5)) > /dev/null & p=$!; sleep $T
    kill -0 $p || { echo "$e ended before its reading" >&2; exit 1; }
    "$BIN/memtree" $p | sed -E "s/.*\"count\":([0-9]+),\"mb\":([0-9.]+).*/{\"at_s\":$T,\"extension\":\"$e\",\"procs\":\1,\"mb\":\2}/"; kill -9 $p ) & jobs+=($!)
done; for j in "${jobs[@]}"; do wait "$j" || failed=1; done; exit ${failed:-0}
