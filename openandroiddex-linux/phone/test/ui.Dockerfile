# A Void Linux with what the phone's own desktop has (GTK 3, xfwm4, Arc, Cantarell), plus what
# it takes to look at our windows without a screen: Xvfb, xdotool, ImageMagick, valgrind.
# Made and used by ui-shots.sh and ui-drive.sh. The image is the distro the phone gets.
FROM ghcr.io/void-linux/void-glibc-full:latest
RUN xbps-install -Syu xbps && xbps-install -yu
RUN xbps-install -y bash procps-ng gcc libsanitizer-devel make pkg-config gtk+3-devel glib-devel \
      xorg-server-xvfb xfwm4 xfce4-settings xfconf Thunar mousepad dbus dbus-x11 \
      arc-theme adwaita-icon-theme cantarell-fonts dejavu-fonts-ttf \
      noto-fonts-emoji noto-fonts-ttf xdotool xprop xwininfo xrandr xset xsetroot xclip ImageMagick valgrind python3 at-spi2-core librsvg-utils
WORKDIR /src
