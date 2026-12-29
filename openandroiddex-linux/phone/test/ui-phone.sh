#!/bin/bash
# ui-phone.sh -- the windows of Messages on a real phone: in its own Linux, but on a screen (:9), a bus and
# a home of their own that nobody sees, and with the pretend phone and its invented people. The desktop of
# whoever owns the phone, and what is written there, is not touched and not looked at.
#
# Needs adb, Docker, a phone with our Linux on it, and a launcher that can be debugged (run-as).
#
#   export ADB=adb SERIAL=...             (adb devices)
#   ./ui-phone.sh build                   the program and the tests' eyes for the phone's processor, to ../build/ui-phone
#   ./ui-phone.sh put                     to the phone, into its Linux's /tmp
#   ./ui-phone.sh fonts                   how many fonts it has for which script
#   ./ui-phone.sh shots [LOOK] [WORDS]    the pictures of ui-shots.py, to ../build/ui-phone; "here" is UI_SIZE
#   ./ui-phone.sh drive [WORDS]           the tests of ui-drive.py
#   ./ui-phone.sh times [--long MINUTES] [SIZE]      the numbers of ui-times.py
#   ./ui-phone.sh away                    ends it all, and leaves nothing there
#
# UI_SIZE=810x1520 is a phone's own screen as the Linux desktop has it. UI_SPEAK="--lang de" takes the
# pictures in another language. All of it runs at most AT_MOST seconds (3000): a cable may be pulled.
set -euo pipefail
cd "$(dirname "$0")"
export MSYS_NO_PATHCONV=1
ADB=${ADB:-adb} APP=${LAUNCHER:-com.ccrstech.openandroiddex.launcher} CROSS=${OADX_UI_CROSS:-oadx-phone-ui-cross}
OUT=../build/ui-phone THERE=files/linux/tmp/ui-phone
here() { (cd "$1" && { pwd -W 2>/dev/null || pwd; }); }
quoted() { printf "'%s'" "${1//\'/\'\\\'\'}"; }
app() { "$ADB" -s "$SERIAL" shell -T "run-as $APP sh -c $(quoted "$1")" </dev/null; }

# One command in the phone's Linux, as the launcher starts its own programs, in the folder of the tests.
guest() {
  local lib
  lib=$("$ADB" -s "$SERIAL" shell -T "dumpsys package $APP" </dev/null | tr -d '\r' | sed -n '0,/legacyNativeLibraryDir=/s/^.*legacyNativeLibraryDir=//p')/arm64
  app "F=\$(pwd)/files/linux; export PROOT_TMP_DIR=\$F/tmp PROOT_LOADER=$lib/libloader.so
    [ \"\$(cat \$F/noseccomp 2>/dev/null)\" = 1 ] && export PROOT_NO_SECCOMP=1
    exec $lib/libproot.so -0 --link2symlink -r \$F/rootfs -b /dev -b /proc -b /sys -b \$F/tmp:/tmp -b \$F/shm:/dev/shm \
      -b \$F/tmp/ui-phone/link:/usr/local/lib/oadx-phone/link -b /system/fonts:/usr/local/lib/oadx-phone/fonts \
      -w /tmp/ui-phone/test /usr/bin/env -i HOME=/tmp/ui-phone TERM=xterm \
      PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin XDG_CONFIG_DIRS=/usr/local/etc/xdg:/etc/xdg \
      XDG_DATA_DIRS=/usr/local/share:/usr/share PYTHONDONTWRITEBYTECODE=1 UI_DISPLAY=9 UI_SOCKET=oadx-ui-phone \
      UI_PATIENCE=${UI_PATIENCE:-4} UI_SIZE=${UI_SIZE:-810x1520} UI_APP=/tmp/ui-phone/oadx-phone UI_EYES=/tmp/ui-phone/ui-eyes.so \
      UI_PICTURES=/tmp/ui-phone/shots timeout -k 10 ${AT_MOST:-3000} /bin/sh -c $(quoted "$1")"
}

case ${1:-} in
  build)
    docker build -q --target tools -t "$CROSS" "$(here ..)" >/dev/null
    docker run --rm --network none --cpus 4 --memory 4g -v "$(here ..):/src" -w /src "$CROSS" sh -ec '
      make -s -j4 TRIPLET=aarch64-linux-gnu OUT=/tmp/arm /tmp/arm/oadx-phone
      mkdir -p build/ui-phone && cp /tmp/arm/oadx-phone build/ui-phone/
      export PKG_CONFIG_LIBDIR=/usr/lib/aarch64-linux-gnu/pkgconfig:/usr/share/pkgconfig
      aarch64-linux-gnu-gcc -shared -fPIC -Wall -Wextra -Wno-unused-parameter -O1 -o build/ui-phone/ui-eyes.so \
        test/ui-eyes.c $(pkg-config --cflags --libs gtk+-3.0 gio-unix-2.0)' ;;
  put)
    app "rm -rf $THERE; mkdir -p $THERE/test $THERE/words"
    printf 'oadx-ui-phone' >"$OUT/link"
    tar -cf - -C "$OUT" oadx-phone ui-eyes.so link -C .. ../words -C ../test fake_phone.py ui_fake.py ui_desk.py ui-shots.py \
      ui-drive.py ui-times.py ui-desk.sh | "$ADB" -s "$SERIAL" exec-in "run-as $APP tar -xf - -C $THERE"
    app "cd $THERE; mv *.py *.sh test/; chmod 755 oadx-phone test/ui-desk.sh; ls | wc -l" ;;
  fonts)
    guest 'f=/usr/local/lib/oadx-phone/fonts.conf; [ ! -f $f ] || export FONTCONFIG_FILE=$f
      for l in en ar he hi gu bn ta te th zh-cn zh-tw ja ko ka am und-zsye; do echo "$l: $(fc-list ":lang=$l" | wc -l)"; done
      for l in en ar hi gu th zh-cn ja ko; do echo "$l is drawn with: $(fc-match "Sans:lang=$l" family)"; done; fc-match emoji family' ;;
  shots)
    guest "python3 ui-shots.py ${2:-here} ${UI_SPEAK:-} ${*:3}" || true
    "$ADB" -s "$SERIAL" exec-out "run-as $APP tar -cf - -C $THERE shots" | tar -xf - -C "$OUT" ;;
  drive) guest "python3 ui-drive.py ${*:2}" ;;
  times) guest "python3 ui-times.py ${*:2}" ;;
  away)
    # Only what was started here: the pretend phone, the program and the screen know each other by the display's number.
    guest 'UI_DISPLAY=9 ./ui-desk.sh stop' || true
    app "rm -rf $THERE files/linux/tmp/ui-desk-9 files/linux/tmp/ui-program.log files/linux/tmp/.X9-lock files/linux/tmp/.X11-unix/X9; ls -a files/linux/tmp | grep -c ui- || true" ;;
  *) sed -n '2,23s/^# \{0,1\}//p' "$0"; exit 2 ;;
esac
