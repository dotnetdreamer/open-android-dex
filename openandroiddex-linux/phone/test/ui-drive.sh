#!/bin/bash
# ui-drive.sh -- uses the windows of Messages as a person does and checks what came of it
# (ui-drive.py), in several containers side by side (ui-box.sh).
#
#   ./ui-drive.sh [-p] [words]    all tests, or those with one of these words in their name;
#                                 -p: a picture of the end of each, not only of those that failed
#   UI_STAGE=1 ./ui-drive.sh      the same in a Linux without a desktop, where Messages is all there is
#
# The pictures are in ../build/ui-drive. JOBS says how many containers there are at a time.
set -euo pipefail
cd "$(dirname "$0")"
jobs=${JOBS:-4} logs=../build/ui-drive
mkdir -p "$logs"
rm -f "$logs"/*.log "$logs"/BAD-*.png
[ -n "${UI_APP:-}" ] || ./ui-box.sh build
for i in $(seq "$jobs"); do
  ./ui-box.sh run python3 ui-drive.py --part "$i/$jobs" "$@" >"$logs/$i.log" 2>&1 &
done
wait
grep -hv '^[0-9]* of [0-9]* as they' "$logs"/*.log || true
awk '/^[0-9]+ of [0-9]+ as they/ { ok += $1; all += $3; n++; if ($9 + 0 > s) s = $9 + 0 }
     END { printf "%d of %d as they should be, in %d s\n", ok, all, s; exit !(all && ok == all && n == '"$jobs"') }' "$logs"/*.log
