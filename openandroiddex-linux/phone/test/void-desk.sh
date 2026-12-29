#!/bin/bash
# void-desk.sh -- the phone's Linux desktop in a container, for looking at the Messages program
# and for its tests: a real Void Linux with the guest's own packages, settings and session (see
# void-desk/Dockerfile), and in it the program and its files as the phone app installs them.
# Run it from Git Bash on Windows or any shell on Linux; needs only Docker, and ../build.sh before.
#
#   ./void-desk.sh build                 make the image (some minutes, once)
#   ./void-desk.sh start [1280x800] [full]   start the desktop; "full" with XFCE's panel, and then
#                                        the program starts with the session, as on the phone
#   ./void-desk.sh app [ARGUMENT...]     start the program there, as a click in the menu does
#   ./void-desk.sh phone [ARGUMENT...]   start the pretend phone there (fake_phone.py's arguments)
#   ./void-desk.sh tell COMMANDS         tell the pretend phone something: tell 'code; link pc'
#   ./void-desk.sh run COMMAND...        run something in it (this folder's parent is at /src)
#   ./void-desk.sh shot FILE.png [X Y W H]   what is on the screen, as a picture on this computer
#   ./void-desk.sh stop                  stop and remove the container (the image stays)
#
# OADX_DESK names the container, so that two people can have one each: OADX_DESK=oadx-desk-2.
# OADX_FONTS is a folder with the fonts of an Android phone (its /system/fonts), which on a phone
# the program has beside the guest's own. Without them there are boxes for Chinese, Hindi, emoji.
set -euo pipefail
cd "$(dirname "$0")"
export MSYS_NO_PATHCONV=1      # Git Bash would turn /src into C:/Program Files/Git/src

NAME=${OADX_DESK:-oadx-phone-desk}
IMAGE=${OADX_DESK_IMAGE:-$NAME-image}
here() { (cd "$1" && { pwd -W 2>/dev/null || pwd; }); }
in_desk() { docker exec "$@"; }

# The program and the files around it, to where the phone app puts them. The program only when there
# is a newer one: a running one keeps its file.
install() {
  in_desk "$NAME" sh -c '
    b=/src/build/bin/$(uname -m)/oadx-phone to=/usr/local/lib/oadx-phone
    [ -f "$b" ] || { echo "no program yet: run ../build.sh here" >&2; exit 1; }
    cp -r /src/guest/. /
    chmod 755 /usr/local/bin/oadx-messages /usr/local/share/applications/oadx-messages.desktop
    cp /src/src/icons/oadx-messages-128.png $to/oadx-messages.png
    [ "$(sha256sum <"$b")" = "$(sha256sum <$to/oadx-phone 2>/dev/null)" ] || { cp "$b" $to/new && chmod 755 $to/new && mv $to/new $to/oadx-phone; }'
}

case ${1:-} in
  build) docker build --target work -t "$IMAGE" void-desk ;;
  start)
    fonts=()
    [ -z "${OADX_FONTS:-}" ] || fonts=(-v "$(here "$OADX_FONTS"):/usr/local/lib/oadx-phone/fonts:ro")
    docker run -d --name "$NAME" --hostname desk --cpus 4 --memory 4g --shm-size 256m --cap-add SYS_PTRACE \
      -v "$(here ..):/src" ${fonts[@]+"${fonts[@]}"} -w /src "$IMAGE" \
      sh -c 'until [ -e /tmp/installed ]; do sleep .1; done; exec desk "$@"' sh "${2:-1280x800}" "${3:-}" >/dev/null
    install
    in_desk "$NAME" touch /tmp/installed
    for _ in $(seq 100); do in_desk "$NAME" xprop -root _NET_SUPPORTING_WM_CHECK 2>/dev/null | grep -q window && break; sleep .2; done
    echo "$NAME is up" ;;
  app)   shift; install; in_desk -d "$NAME" sh -c 'exec oadx-messages "$@" >/tmp/app.log 2>&1' sh "$@" ;;
  phone) shift; in_desk -d "$NAME" sh -c 'exec python3 /src/test/fake_phone.py "$@" >/tmp/phone.log 2>&1' sh "$@" ;;
  tell)  shift; in_desk "$NAME" python3 /src/test/fake_phone.py --tell "$*" ;;
  run)   shift; in_desk "$NAME" "$@" ;;
  shot)
    if [ $# -ge 6 ]; then in_desk "$NAME" import -window root -crop "$5x$6+$3+$4" +repage png:- > "$2"
    else in_desk "$NAME" import -window root png:- > "$2"; fi ;;
  stop)  docker rm -f "$NAME" >/dev/null && echo "$NAME is gone" ;;
  *) sed -n '2,20s/^# \{0,1\}//p' "$0"; exit 2 ;;
esac
