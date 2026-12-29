#!/bin/bash
# ui-shots.sh -- pictures of every state the windows of Messages have (ui-shots.py), in several
# sizes, light and dark, each look in a container of its own (ui-box.sh).
#
#   ./ui-shots.sh [LOOK...] [-- words]     all looks, or these ("ui-shots.py --looks" names them);
#                                          words: only the scenes with one of them in their name
#
# The pictures are in ../build/ui-shots, a folder for each look. JOBS says how many containers there
# are at a time. UI_SPEAK="--lang de" takes them in another language. As it is in a Linux without a desktop, in the
# window on the computer: UI_STAGE=1 UI_SIZE=1080x760 ./ui-shots.sh here here-light
set -euo pipefail
cd "$(dirname "$0")"
looks=()
while [ $# -gt 0 ] && [ "$1" != -- ]; do looks+=("$1"); shift; done
[ $# -eq 0 ] || shift
[ -n "${UI_APP:-}" ] || ./ui-box.sh build
[ ${#looks[@]} -gt 0 ] || read -ra looks <<<"$(./ui-box.sh run python3 ui-shots.py --looks)"
# shellcheck disable=SC2086
printf '%s\n' "${looks[@]}" | xargs -P "${JOBS:-4}" -I{} ./ui-box.sh run python3 ui-shots.py {} ${UI_SPEAK:-} "$@"
