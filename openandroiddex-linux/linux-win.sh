#!/system/bin/sh
# linux-win.sh — the guest's second X display, where Linux apps open as
# windows of their own on the desktop instead of inside XFCE. POSIX sh for
# toybox /system/bin/sh, like linux-rt.sh, whose rules it follows.
#
# Spawned by the app's LinuxService, which keeps this script's stdin and
# writes one line per command:
#   run <base64 of a shell command>   start an app on :2
#   quit                              end the session
# stdin closing (the app process went away) ends it too.
#
# What runs inside the guest (loopback only, no root anywhere):
#   Xvnc :2     tcp 5902 for a VNC viewer, if anyone ever wants to look —
#               VncAuth against /root/.vnc/passwd, the desktop's password.
#               Its X socket is the abstract @/tmp/.X11-unix/X2, and that is
#               what the launcher connects to: it is this display's window
#               manager (LinuxWm), and the only thing that ever draws its
#               windows. -auth makes every client show the cookie the app
#               wrote, since an abstract socket is reachable by any app on
#               the phone.
#   dbus        a session bus of its own, unix:abstract=dex-win-bus — NOT the
#               XFCE desktop's: apps that keep one instance (a terminal, the
#               file manager, Firefox) hand a second launch to the first one
#               over the bus, and one on :1 would open the window on :1.
#   pulseaudio  tcp 4714 control, tcp 6082 the tap the app's LinuxAudio
#               plays — the desktop's /etc/pulse/dex.pa with each port one
#               higher. A daemon of its own, never the desktop's: either
#               session can end while the other runs on, and a shared daemon
#               dies with whichever session started it.
#
# Two facts load-bearing in linux-rt.sh hold here too:
#  1. This script makes itself a session leader, so its pid is a process-group
#     id and `kill -9 -<pid>` takes the whole container down — proot and every
#     app started here, since they are started without setsid and never leave
#     the group.
#  2. It removes win.pid when proot exits; win.pid is what the app reads as
#     "the window session is up".

ROOT=${LINUX_ROOT:-/data/local/tmp/linux}

# `setsid sh "$0"`, not `setsid "$0"`: the script lives in app storage, which
# may not be executed (W^X), and -w for Android 11. See linux-rt.sh.
if [ -z "$LINUX_WIN_SETSID" ] && [ -x /system/bin/setsid ]; then
  LINUX_WIN_SETSID=1
  export LINUX_WIN_SETSID
  exec /system/bin/setsid $LINUX_SETSID_WAIT /system/bin/sh "$0" "$@"
fi

echo $$ > "$ROOT/win.pid"

# The X screen is the desktop display, pixel for pixel: the window manager
# keeps every X window exactly where its Android window is, so the two share
# one set of screen coordinates. Written by the app just before the spawn.
GEO=$(cat "$ROOT/win-geometry" 2>/dev/null)
[ -n "$GEO" ] || GEO=1920x1080
DPI=$(cat "$ROOT/win-dpi" 2>/dev/null)
[ -n "$DPI" ] || DPI=96

mkdir -p "$ROOT/tmp" "$ROOT/shm"

PROOT=${LINUX_PROOT:-$ROOT/proot/root/bin/proot}
[ "$(cat "$ROOT/noseccomp" 2>/dev/null)" = 1 ] && export PROOT_NO_SECCOMP=1
export PROOT_LOADER=${PROOT_LOADER:-$ROOT/proot/root/libexec/proot/loader}
export PROOT_LOADER_32=${PROOT_LOADER_32:-$ROOT/proot/root/libexec/proot/loader32}
export PROOT_TMP_DIR=$ROOT/tmp

# The same two storage binds as the desktop, and for the same reasons — see
# linux-rt.sh, including why a bad -b source must never reach proot.
STORAGE=${LINUX_STORAGE:-/sdcard}
STORAGE_BIND=
[ -r "$STORAGE" ] && STORAGE_BIND="-b $STORAGE:/root/storage"
SHARED=${LINUX_SHARED:-}
SHARED_BIND=
if [ -n "$SHARED" ]; then
  mkdir -p "$SHARED" 2>/dev/null
  if [ -w "$SHARED" ]; then
    mkdir -p "$ROOT/rootfs/root/Desktop/LinuxOnDeX" 2>/dev/null
    chmod 755 "$ROOT/rootfs/root/Desktop/LinuxOnDeX" 2>/dev/null
    SHARED_BIND="-b $SHARED:/root/Desktop/LinuxOnDeX"
  fi
fi
# The desktop's empty PCI bus, for the reason it has one: see linux-rt.sh.
# Chromium's GPU process dies at its start without it, wherever the guest has
# libpci.
PCI_BIND=
mkdir -p "$ROOT/pci/devices" 2>/dev/null
[ -d "$ROOT/pci/devices" ] && PCI_BIND="-b $ROOT/pci:/sys/bus/pci"
# The phone's own fonts, for the program that has a folder for them: see
# linux-rt.sh.
FONTS_BIND=
[ -d "$ROOT/rootfs/usr/local/lib/oadx-phone/fonts" ] && [ -r /system/fonts ] \
  && FONTS_BIND="-b /system/fonts:/usr/local/lib/oadx-phone/fonts"

# How Chromium draws, the same file linux-rt.sh writes and for the same reasons
# (see it there): a window of its own may be the only way someone runs Chromium,
# with no desktop ever started to write it.
if [ -d "$ROOT/rootfs/etc/chromium.d" ]; then
  cat > "$ROOT/rootfs/etc/chromium.d/oadx-gpu" 2>/dev/null <<'GPUEOF'
# Written by LinuxOnDroid each time one of its X displays starts: the desktop's
# (linux-rt.sh) or the one for apps in windows of their own (linux-win.sh).
# Read by /usr/bin/chromium on every launch, in that launch's environment.
# On an Adreno phone whose session found the GPU working, Chromium draws through
# ANGLE on Vulkan, straight on the phone's driver (Turnip), not GL through Zink:
# with Zink under its GPU compositing, Chromium leaves full screen the moment it
# enters it (a video's, F11's). Anywhere else this adds nothing.
if [ "$OADX_GPU" = turnip ] && [ "$MESA_LOADER_DRIVER_OVERRIDE" = zink ]; then
  CHROMIUM_FLAGS="$CHROMIUM_FLAGS --use-angle=vulkan --enable-features=Vulkan"
fi
GPUEOF
fi
# The Vulkan loader in Chromium's own folder, where ANGLE looks for it, as
# linux-rt.sh links it and for the same reason (see it there): without it, Void's
# Chromium draws everything in software.
CHR=$ROOT/rootfs/usr/lib/chromium
if [ -f "$CHR/libGLESv2.so" ] && [ -e "$CHR/../libvulkan.so.1" ] \
   && [ ! -e "$CHR/libvulkan.so.1" ] && [ ! -L "$CHR/libvulkan.so.1" ]; then
  ln -s ../libvulkan.so.1 "$CHR/libvulkan.so.1" 2>/dev/null \
    && echo "chromium: Vulkan loader linked into /usr/lib/chromium"
fi

# The guest side, as one single-quoted string. NO APOSTROPHES ANYWHERE IN IT,
# prose included — see the same warning in linux-rt.sh.
#
# Every app gets the desktop session environment, plus:
#   LANG C.UTF-8 — glibc has it built in, and without a UTF-8 locale a
#     terminal shows an accented letter, a dash or any CJK as nothing at all;
#   GDK_BACKEND x11, QT_QPA_PLATFORM xcb, MOZ_ENABLE_WAYLAND 0 — there is only
#     X here;
#   NO_AT_BRIDGE 1 — no accessibility bus to wait for.
# Apps start in the background with stdin from /dev/null: the session reads
# its commands from stdin, and an app holding it would swallow the next one.
#
# xset r off: keys come from Android, which repeats a held key by itself;
# X repeating it as well would type everything twice.
SESSION='rm -f /tmp/.X2-lock /tmp/.X11-unix/X2
mkdir -p /tmp/runtime-root && chmod 700 /tmp/runtime-root
# The GPU, exactly as in linux-rt.sh: probed beside the Xvnc start, and only a
# yes exported, after Xvnc and before the bus and every app.
GPUPROBE=
GPUDIR=/usr/local/lib/openandroiddex/gpu
# VirGL (OADX_GPU=virgl), on a GPU no driver of ours runs: the app runs a
# server on the Android side, on the phone own GL driver, at
# /tmp/.virgl_test, and Mesa in here reaches it as GALLIUM_DRIVER=virpipe.
# Its probe asks Mesa for a GL context that way and wants a VirGL renderer,
# through EGL, or through GLX on this display where the guest has no EGL.
if [ "$OADX_GPU" = virgl ]; then
  if [ -S /tmp/.virgl_test ] && [ -x $GPUDIR/oadx-glprobe ]; then
    GALLIUM_DRIVER=virpipe LIBGL_ALWAYS_SOFTWARE=1 DISPLAY=:2 XAUTHORITY=/tmp/.oadx-win.xauth \
      timeout 15 $GPUDIR/oadx-glprobe >/tmp/.oadx-win-gpu 2>&1 &
    GPUPROBE=$!
  else
    echo "no VirGL server at /tmp/.virgl_test" >/tmp/.oadx-win-gpu
    echo "gpu: not used -- no VirGL server at /tmp/.virgl_test"
  fi
elif [ -n "$OADX_GPU" ] && [ -x $GPUDIR/oadx-vkprobe ] && [ -f $GPUDIR/${OADX_GPU}_icd.json ]; then
  VK_ICD_FILENAMES=$GPUDIR/${OADX_GPU}_icd.json \
    timeout 15 $GPUDIR/oadx-vkprobe >/tmp/.oadx-win-gpu 2>&1 &
  GPUPROBE=$!
fi
Xvnc :2 -geometry GEOMETRY -depth 24 -dpi DPIVALUE -rfbport 5902 -localhost \
  -rfbauth /root/.vnc/passwd -SecurityTypes VncAuth \
  -auth /tmp/.oadx-win.xauth -nolisten tcp &
XVNC=$!
export DISPLAY=:2 XAUTHORITY=/tmp/.oadx-win.xauth
if [ -n "$GPUPROBE" ]; then
  wait $GPUPROBE
  GPURC=$?
  if [ "$OADX_GPU" = virgl ] && [ $GPURC = 0 ]; then
    echo "gpu: VirGL, $(head -c 200 /tmp/.oadx-win-gpu)"
    export GALLIUM_DRIVER=virpipe
  elif [ "$OADX_GPU" = virgl ] && [ $GPURC = 2 ]; then
    # No Mesa in this guest yet, so no GL app either: the server was
    # checked on the Android side, and an app installed later gets it.
    echo "gpu: VirGL, not checked in the guest -- $(head -c 200 /tmp/.oadx-win-gpu)"
    export GALLIUM_DRIVER=virpipe
  elif [ $GPURC = 0 ]; then
    echo "gpu: $(head -c 200 /tmp/.oadx-win-gpu)"
    export MESA_LOADER_DRIVER_OVERRIDE=zink LIBGL_KOPPER_DRI2=1 MESA_VK_WSI_DEBUG=sw
  else
    echo "gpu: not used -- $(head -c 300 /tmp/.oadx-win-gpu)"
  fi
fi
n=0
until xset q >/dev/null 2>&1; do
  n=$((n + 1))
  [ $n -gt 150 ] && break
  sleep 0.2
done
xset r off 2>/dev/null
dbus-daemon --session --address=unix:abstract=dex-win-bus --nofork &
DBUS=$!
# Sound: the desktop daemon script with its two ports moved, and a runtime
# directory of its own, because the pid file in there is how pulseaudio tells
# that one is already running, and the desktop daemon may well be. Not
# daemonised, for the group kill, and the directory cleared first for a pid
# file a killed session left behind, both exactly as in linux-rt.sh. The bus
# is named because DISPLAY is set by now, and without one D-Bus would try to
# launch a bus of its own off the X display.
PULSE=
if [ -x /usr/bin/pulseaudio ] && [ -f /etc/pulse/dex.pa ] && \
    sed -e s/port=4713/port=4714/ -e s/port=6081/port=6082/ /etc/pulse/dex.pa \
      >/tmp/.oadx-win.pa && grep -q port=6082 /tmp/.oadx-win.pa; then
  rm -rf /tmp/runtime-root/pulse-win
  XDG_RUNTIME_DIR=/tmp/runtime-root PULSE_RUNTIME_PATH=/tmp/runtime-root/pulse-win \
    DBUS_SESSION_BUS_ADDRESS=unix:abstract=dex-win-bus \
    pulseaudio -n --file=/tmp/.oadx-win.pa \
    --exit-idle-time=-1 --disallow-exit=1 --disable-shm=1 &
  PULSE=$!
fi
export DBUS_SESSION_BUS_ADDRESS=unix:abstract=dex-win-bus \
  XDG_RUNTIME_DIR=/tmp/runtime-root XDG_SESSION_TYPE=x11 \
  XDG_CURRENT_DESKTOP=XFCE LANG=C.UTF-8 \
  PULSE_SERVER=tcp:127.0.0.1:4714 \
  GDK_BACKEND=x11 QT_QPA_PLATFORM=xcb NO_AT_BRIDGE=1 \
  MOZ_DISABLE_CONTENT_SANDBOX=1 MOZ_DISABLE_GMP_SANDBOX=1 \
  MOZ_DISABLE_RDD_SANDBOX=1 MOZ_DISABLE_SOCKET_PROCESS_SANDBOX=1 \
  MOZ_DISABLE_UTILITY_SANDBOX=1 MOZ_DISABLE_GPU_SANDBOX=1 \
  MOZ_CRASHREPORTER_DISABLE=1 MOZ_ENABLE_WAYLAND=0 MOZ_SHM_NO_SEALS=1
# The first app waits for the sound server, a few seconds at most: a browser
# picks its audio output once, at start, and one that found no server then
# stays silent until it is restarted.
if [ -n "$PULSE" ] && [ -x /usr/bin/pactl ]; then
  n=0
  until pactl info >/dev/null 2>&1; do
    n=$((n + 1))
    [ $n -gt 25 ] && break
    kill -0 $PULSE 2>/dev/null || break
    sleep 0.2
  done
fi
echo "window session up on :2"
while read -r verb arg; do
  case "$verb" in
    run)
      cmd=$(printf %s "$arg" | base64 -d 2>/dev/null)
      [ -n "$cmd" ] || continue
      echo "run: $cmd"
      # Through oadx-run where the app put it in: the app then runs in an
      # Android process of its own, apart from this session (see oadx-run).
      if [ -x /usr/local/bin/oadx-run ]; then
        /usr/local/bin/oadx-run /bin/sh -c "$cmd" </dev/null >>/tmp/oadx-win-apps.log 2>&1 &
      else
        sh -c "$cmd" </dev/null >>/tmp/oadx-win-apps.log 2>&1 &
      fi
      ;;
    quit)
      break
      ;;
  esac
done
kill -9 $DBUS $XVNC $PULSE 2>/dev/null
exit 0'

SESSION=$(echo "$SESSION" | sed -e "s/GEOMETRY/$GEO/" -e "s/DPIVALUE/$DPI/")

# Not exec'd, for the same reason as linux-rt.sh: this script outlives proot
# by exactly long enough to clear win.pid. --kill-on-exit takes every app
# with the session when it ends.
#
# stdin goes in through fd 3: a shell without job control gives a background
# job /dev/null for stdin, and the session would read "end of input" before
# its first command.
exec 3<&0
"$PROOT" -0 --link2symlink --kill-on-exit -r "$ROOT/rootfs" \
  -b /dev -b /proc -b /sys -b "$ROOT/tmp:/tmp" -b "$ROOT/shm:/dev/shm" \
  $STORAGE_BIND $SHARED_BIND $PCI_BIND $FONTS_BIND \
  -w /root /usr/bin/env -i HOME=/root TERM=xterm-256color \
  PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
  XDG_CONFIG_DIRS=/usr/local/etc/xdg:/etc/xdg \
  XDG_DATA_DIRS=/usr/local/share/oadx-apps:/usr/local/share:/usr/share \
  OADX_GPU="${LINUX_GPU:-}" \
  /bin/sh -c "$SESSION" <&3 &
PROOT_PID=$!
exec 3<&-
wait "$PROOT_PID"

rm -f "$ROOT/win.pid"
