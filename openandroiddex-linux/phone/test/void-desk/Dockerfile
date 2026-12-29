# The phone's Linux desktop without a phone: a real Void Linux with exactly the packages
# linux-void.sh installs into the guest, for looking at the Messages program and for its tests.
# Started and used through ../void-desk.sh.
#
# Two stages on purpose. "desk" is what a phone has and nothing more: only what runs there may be
# counted on. "work" adds what is needed to build and to look: a compiler, xdotool, ImageMagick.
FROM ghcr.io/void-linux/void-glibc:latest AS desk

# A rolling release: XBPS updates itself first, or it refuses the rest (linux-void.sh does the same).
RUN xbps-install -Syu xbps && xbps-install -yu

# The list of linux-void.sh, word for word.
RUN xbps-install -y xfce4-appfinder xfce4-panel xfce4-session xfce4-settings \
      xfdesktop xfwm4 xfce4-terminal Thunar mousepad dbus dbus-x11 xset xsetroot \
      xrandr xrdb xkbcomp xkeyboard-config font-misc-misc tigervnc arc-theme \
      adwaita-icon-theme cantarell-fonts dejavu-fonts-ttf python3 pulseaudio \
      pulseaudio-utils pavucontrol xfce4-pulseaudio-plugin curl mesa-dri \
 && xbps-reconfigure -a >/dev/null 2>&1 && dbus-uuidgen --ensure

# The desktop's look, as linux-setup.sh leaves it (/usr/local/etc/xdg).
COPY xsettings.xml /usr/local/etc/xdg/xfce4/xfconf/xfce-perchannel-xml/xsettings.xml
COPY xfwm4.xml /usr/local/etc/xdg/xfce4/xfconf/xfce-perchannel-xml/xfwm4.xml
COPY desk /usr/local/bin/desk

# The guest's environment, from linux-rt.sh. Root there too.
ENV HOME=/root DISPLAY=:1 DBUS_SESSION_BUS_ADDRESS=unix:abstract=dex-session-bus \
    XDG_RUNTIME_DIR=/tmp/runtime-root XDG_SESSION_TYPE=x11 PULSE_SERVER=tcp:127.0.0.1:4713 \
    XDG_CONFIG_DIRS=/usr/local/etc/xdg:/etc/xdg \
    XDG_DATA_DIRS=/usr/local/share/oadx-apps:/usr/local/share:/usr/share
WORKDIR /root
CMD ["desk"]

FROM desk AS work
RUN xbps-install -y gcc pkg-config make gtk+3-devel xdotool ImageMagick xprop wmctrl strace gdb
