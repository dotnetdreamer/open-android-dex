#!/bin/bash
# The phone's desktop without a phone and without a screen: Xvfb, xfwm4 and xfsettingsd with the
# settings linux-setup.sh writes (Arc-Dark, no compositor, animations off, scale 1). Runs inside
# the container of ui.Dockerfile; ui-shots.sh and ui-drive.sh call it.
#
#   ui-desk.sh start [WIDTHxHEIGHT] [theme] [scale] [animations 0|1]
#   ui-desk.sh stop
#   ui-desk.sh size WIDTHxHEIGHT         the screen is that large from now on, see UI_ROOM
#   ui-desk.sh shot FILE [window id]     a picture of the screen, or of one window with its frame
#   . ui-desk.sh env                     DISPLAY and the bus, for a shell
#
# With UI_STAGE=1 it is the phone's small Linux, which has no desktop: our own window manager (oadx-stage, UI_STAGE may
# also be where it lies; else beside the program), and in xfsettingsd's place the file its setup writes.
# UI_ROOM=2000x2000: the screen may be made as large as that later (ui_desk.py, resize ()).
D=${UI_DISPLAY:-5}
R=/tmp/ui-desk-$D
export DISPLAY=:$D
export HOME=$R/home XDG_CONFIG_HOME=$R/home/.config XDG_CACHE_HOME=$R/home/.cache
export DBUS_SESSION_BUS_ADDRESS=unix:path=$R/bus
export NO_AT_BRIDGE=${NO_AT_BRIDGE-1} GTK_A11Y=${GTK_A11Y-none}

case "$1" in
env) ;;
start)
  size=${2:-1280x800}; theme=${3:-Arc-Dark}; scale=${4:-1}; moves=${5:-0}
  "$0" stop
  [ "${UI_STAGE:-}" != 1 ] || UI_STAGE=${UI_APP%/*}/oadx-stage
  mkdir -p "$XDG_CONFIG_HOME/xfce4/xfconf/xfce-perchannel-xml" "$XDG_CACHE_HOME"
  b() { [ "$1" = 1 ] && echo true || echo false; }
  cat > "$XDG_CONFIG_HOME/xfce4/xfconf/xfce-perchannel-xml/xsettings.xml" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<channel name="xsettings" version="1.0">
  <property name="Net" type="empty">
    <property name="ThemeName" type="string" value="$theme"/>
    <property name="IconThemeName" type="string" value="Adwaita"/>
    <property name="CursorBlink" type="bool" value="false"/>
  </property>
  <property name="Gtk" type="empty">
    <property name="FontName" type="string" value="${UI_FONT:-Sans 11}"/>
    <property name="CursorThemeName" type="string" value="Adwaita"/>
    <property name="EnableAnimations" type="bool" value="$(b $moves)"/>
    <property name="DialogsUseHeader" type="bool" value="false"/>
  </property>
  <property name="Xft" type="empty">
    <property name="Antialias" type="int" value="1"/>
    <property name="Hinting" type="int" value="1"/>
    <property name="HintStyle" type="string" value="hintslight"/>
    <property name="RGBA" type="string" value="none"/>
    <property name="DPI" type="int" value="96"/>
  </property>
  <property name="Gdk" type="empty">
    <property name="WindowScalingFactor" type="int" value="$scale"/>
  </property>
</channel>
EOF
  cat > "$XDG_CONFIG_HOME/xfce4/xfconf/xfce-perchannel-xml/xfwm4.xml" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<channel name="xfwm4" version="1.0">
  <property name="general" type="empty">
    <property name="theme" type="string" value="$theme"/>
    <property name="title_font" type="string" value="Sans Bold 10"/>
    <property name="button_layout" type="string" value="|HMC"/>
    <property name="use_compositing" type="bool" value="false"/>
    <property name="vblank_mode" type="string" value="off"/>
    <property name="box_move" type="bool" value="true"/>
    <property name="box_resize" type="bool" value="true"/>
  </property>
</channel>
EOF
  # A busy computer lets go of a key too late now and then, and there would be two letters.
  cat > "$XDG_CONFIG_HOME/xfce4/xfconf/xfce-perchannel-xml/keyboards.xml" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<channel name="keyboards" version="1.0">
  <property name="Default" type="empty">
    <property name="KeyRepeat" type="bool" value="false"/>
  </property>
</channel>
EOF
  # A phone's own Linux has Xvnc instead. Nothing can connect to this one. (Without -noreset it begins
  # anew when the first one that looks at it goes, and whoever comes at that moment is turned away.)
  if command -v Xvfb >/dev/null; then
    Xvfb :$D -screen 0 "${UI_ROOM:-$size}x24" -dpi 96 -noreset -nolisten tcp >"$R/screen.log" 2>&1 & echo $! >>"$R/pids"
  else
    # (It ends at once when it has no way at all to look at it from outside: a file in our own folder is one.)
    Xvnc :$D -geometry "$size" -depth 24 -dpi 96 -noreset -nolisten tcp -rfbport -1 -rfbunixpath "$R/vnc" -rfbunixmode 0600 \
      -SecurityTypes None >"$R/screen.log" 2>&1 & echo $! >>"$R/pids"
  fi
  # (A computer that is busy with other things takes its time over this.)
  for i in $(seq 400); do xset q >/dev/null 2>&1 && break; sleep 0.1; done
  xset q >/dev/null 2>&1 || { echo "the screen did not come up: $(cat "$R/screen.log")" >&2; exit 1; }
  dbus-daemon --session --address="$DBUS_SESSION_BUS_ADDRESS" --nofork --nopidfile >"$R/bus.log" 2>&1 & echo $! >>"$R/pids"
  for i in $(seq 50); do [ -S "$R/bus" ] && break; sleep 0.1; done
  [ -z "${UI_ROOM:-}" ] || "$0" size "$size"
  if [ -n "${UI_STAGE:-}" ]; then
    # What linux-setup.sh writes for a small Linux, with this theme and this motion.
    mkdir -p "$R/xdg/gtk-3.0"
    cat > "$R/xdg/gtk-3.0/settings.ini" <<EOF
[Settings]
gtk-theme-name=$theme
gtk-icon-theme-name=Adwaita
gtk-cursor-theme-name=Adwaita
gtk-cursor-theme-size=24
gtk-font-name=${UI_FONT:-Sans 11}
gtk-enable-animations=$moves
gtk-cursor-blink=0
gtk-enable-event-sounds=0
gtk-enable-input-feedback-sounds=0
gtk-dialogs-use-header=0
gtk-xft-antialias=1
gtk-xft-hinting=1
gtk-xft-hintstyle=hintslight
gtk-xft-rgba=none
gtk-xft-dpi=98304
EOF
    # (The tests start the program themselves, and more than once.)
    "$UI_STAGE" true >"$R/stage.log" 2>&1 & echo $! >>"$R/pids"
    for i in $(seq 80); do xprop -root _NET_SUPPORTING_WM_CHECK 2>/dev/null | grep -q 0x && break; sleep 0.1; done
    exit
  fi
  xfsettingsd --no-daemon >"$R/xfsettingsd.log" 2>&1 & echo $! >>"$R/pids"
  xsetroot -solid "#21242b"
  xfwm4 >"$R/xfwm4.log" 2>&1 & echo $! >>"$R/pids"
  # Nor has it anything to look at windows with: there they are given time.
  command -v xprop >/dev/null || { sleep 6; exit; }
  for i in $(seq 80); do xprop -root _NET_SUPPORTING_WM_CHECK 2>/dev/null | grep -q 0x && break; sleep 0.1; done
  # The font and the theme are there once a window of xfsettingsd has them: a program that starts
  # before that has other letters for a moment, and things stand elsewhere.
  settled() {
    for w in $(xwininfo -root -tree 2>/dev/null | awk '/ 1x1[+]/ { print $1 }'); do
      xprop -id "$w" _XSETTINGS_SETTINGS 2>/dev/null | grep -q ' = ' && return 0
    done
    return 1
  }
  for i in $(seq 80); do settled && break; sleep 0.1; done
  ;;
stop)
  # Only what this script started, by its number.
  [ -f "$R/pids" ] && tac "$R/pids" | while read -r p; do kill "$p" 2>/dev/null; done
  sleep 0.2; rm -rf "$R"
  ;;
size)
  # As a viewer does whose edge is dragged, or a phone that is turned.
  w=${2%x*} h=${2#*x} out=$(xrandr | awk '/ connected/ { print $1; exit }')
  if ! xrandr | grep -q "^ *$2 "; then
    xrandr --newmode "$2" 100 $w $((w + 1)) $((w + 2)) $((w + 3)) $h $((h + 1)) $((h + 2)) $((h + 3)) && xrandr --addmode "$out" "$2"
  fi
  xrandr --output "$out" --mode "$2"
  ;;
shot)
  if [ -n "$3" ]; then import -window "$3" -frame "$2"; else import -window root "$2"; fi
  ;;
esac
