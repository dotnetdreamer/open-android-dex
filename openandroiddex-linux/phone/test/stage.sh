#!/bin/bash
# stage.sh -- the tests of oadx-stage, the window manager of a Linux without a desktop, in a container
# that is gone afterwards: stage-test.c plays all the programs it has to live with. The program under
# test checks its own memory while it runs. Run it from Git Bash on Windows or any shell on Linux;
# needs only Docker and the image of the windows' tests (./ui-box.sh image, or OADX_UI for its name).
#
#   ./stage.sh                       every test, on Xvfb
#   ./stage.sh a_window dialogs      only these
#   ./stage.sh storm STEPS [SEED]    random steps; the seed is said, and the same does the same again
#   ./stage.sh many N                N storms of 500 steps, each with a seed of its own
#
# PLAIN=1 takes the program as it is built for the phone, and says how long things took.
set -euo pipefail
cd "$(dirname "$0")"
export MSYS_NO_PATHCONV=1      # Git Bash would turn /src into C:/Program Files/Git/src

IMAGE=${OADX_UI:-oadx-phone-ui}
here() { (cd "$1" && { pwd -W 2>/dev/null || pwd; }); }

docker run --rm --init --name "$IMAGE-stage-$$" --network none --cpus 3 --memory 2g --shm-size 256m \
  -v "$(here ..):/src:ro" -w /src -e PLAIN="${PLAIN:-}" "$IMAGE" sh -c '
    set -e
    [ -n "$PLAIN" ] || safe=SAFE=1
    make -s OUT=/tmp/t $safe /tmp/t/oadx-stage
    gcc -std=gnu11 -D_GNU_SOURCE -O1 -g -Wall -Wextra -Werror -o /tmp/t/stage-test test/stage-test.c \
      $(pkg-config --cflags --libs xcb xcb-randr xcb-xtest)
    export DISPLAY=:7 STAGE=/tmp/t/oadx-stage ASAN_OPTIONS=detect_leaks=0 TIMES=$PLAIN
    Xvfb :7 -screen 0 1600x1200x24 >/tmp/xvfb.log 2>&1 &
    [ "$1" = many ] || exec /tmp/t/stage-test "$@"
    bad=0
    for i in $(seq "$2"); do /tmp/t/stage-test storm 500 || bad=$((bad + 1)); done >/tmp/many
    grep FAILED -B1 /tmp/many || true
    echo "$2 storms, $bad failed"
    [ $bad = 0 ]' sh "$@"
