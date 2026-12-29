#!/bin/bash
# ui-box.sh -- a container for each test of the windows of Messages, with the phone's own kind of
# Linux in it (ui.Dockerfile). ui-drive.sh and ui-shots.sh do their work in these.
# Run it from Git Bash on Windows or any shell on Linux; needs only Docker.
#
#   ./ui-box.sh image             make the image (some minutes, once)
#   ./ui-box.sh build             the program, the window manager of a Linux without a desktop (../stage) and the
#                                 tests' eyes (ui-eyes.c), to ../build/ui
#   ./ui-box.sh unit              the tests of ui-text.c, which needs no window (ui-text-test.c)
#   ./ui-box.sh run COMMAND...    that one command in a container of its own, in this folder
#
# OADX_UI names the image and what is started from it, so that two people can have their own.
# What is called UI_... here is there in the container, too: UI_APP is another program to test, and with
# UI_STAGE=1 there is no desktop but only that window manager (ui-desk.sh).
# SAFE=1 builds one that checks its memory while it runs, to ../build/ui-safe: UI_BUILD=ui-safe.
set -euo pipefail
cd "$(dirname "$0")"
export MSYS_NO_PATHCONV=1      # Git Bash would turn /src into C:/Program Files/Git/src

IMAGE=${OADX_UI:-oadx-phone-ui}
BUILD=${UI_BUILD:-ui}
here() { (cd "$1" && { pwd -W 2>/dev/null || pwd; }); }
box() {
  local given=() v
  for v in ${!UI_@}; do given+=(-e "$v=${!v}"); done
  docker run --rm --init --name "$IMAGE-$$-$RANDOM" --network none --cpus "${CPUS:-3}" --memory 3g --shm-size 256m \
    --cap-add SYS_PTRACE -v "$(here ..):/src" -w /src/test -e PYTHONDONTWRITEBYTECODE=1 \
    -e UI_APP="/src/build/$BUILD/oadx-phone" -e UI_EYES="/src/build/$BUILD/ui-eyes.so" ${given[@]+"${given[@]}"} "$IMAGE" "$@"
}

case ${1:-} in
  image) docker build -t "$IMAGE" -f ui.Dockerfile "$(here .)" ;;
  build)
    docker image inspect "$IMAGE" >/dev/null 2>&1 || "./${0##*/}" image
    flags=(CFLAGS=-O2\ -g LDFLAGS=-pie)
    [ -z "${SAFE:-}" ] || flags=(SAFE=1)
    CPUS=6 box sh -c 'o=/src/build/$1; shift; make -s -j6 -C /src "OUT=$o" "$@" "$o/oadx-phone" "$o/oadx-stage" &&
      gcc -shared -fPIC -Wall -Wextra -Wno-unused-parameter -O1 -o "$o/ui-eyes.so" ui-eyes.c \
        $(pkg-config --cflags --libs gtk+-3.0 gio-unix-2.0)' sh "$BUILD" "${flags[@]}" ;;
  unit)
    docker image inspect "$IMAGE" >/dev/null 2>&1 || "./${0##*/}" image
    box sh -c 'gcc -std=gnu11 -D_GNU_SOURCE -O1 -g -fsanitize=address,undefined -fno-sanitize-recover=undefined \
        -Wall -Wextra -Werror -Wno-unused-parameter -o /tmp/test ui-text-test.c ../src/ui-text.c ../src/text.c \
        $(pkg-config --cflags --libs gtk+-3.0 gio-unix-2.0) && G_SLICE=always-malloc /tmp/test' ;;
  run) shift; box "$@" ;;
  *) sed -n '2,16s/^# \{0,1\}//p' "${0##*/}"; exit 2 ;;
esac
