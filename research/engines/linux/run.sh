#!/bin/bash
# run.sh <reps> <out.jsonl> <counts>, inside the container: the site and the three engines by turns, with a virtual screen.
cd /bruma || exit 1
echo /usr/lib/*/webkitgtk-6.0/MiniBrowser > /tmp/minibrowser
node research/engines/site.mjs /suites/speedometer /suites/jetstream > /dev/null & sleep 1
export WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1
for r in $(seq 1 "$1"); do for e in webkitgtk chromium hemoglobin; do
  xvfb-run -a -s '-screen 0 1400x1000x24' dbus-run-session node research/engines/linux/tabs.mjs $e "$3" >> "$2" 2>> "$2.err" || echo "fail $e" >> "$2.err"
done; done
