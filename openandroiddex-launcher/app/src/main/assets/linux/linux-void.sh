# Sourced by linux-setup.sh after extracting the official Void glibc image.
# XBPS uses its own architecture and signed repository from that image.

void_install() { # step percent xbps-install arguments...
  _void_step=$1
  step_begin "$1" "$2" "installing:$1"
  shift 2
  # Only the fixed package names and switches below are passed to this shell.
  # Run the pipeline in the guest's bash so an XBPS failure reaches Retry.
  run_guest "bash /tmp/.oadx-xbps $*" || {
    note "Void: XBPS failed installing $_void_step"
    return 1
  }
  step_end
}

# Neither viewer component is in Void's repositories. Keep the two upstream
# releases together and verify both before unpacking either into the guest.
void_viewer() {
  run_guest 'set -e
    cd /tmp
    curl -fsSL --retry 3 -o novnc.tar.gz https://codeload.github.com/novnc/noVNC/tar.gz/refs/tags/v1.7.0
    curl -fsSL --retry 3 -o websockify.tar.gz https://codeload.github.com/novnc/websockify/tar.gz/refs/tags/v0.13.0
    echo "b1003a11b6e6e8d8f7f5e5586daae7f8ca651d8aee0aa155ff9ac841c48f52c6  novnc.tar.gz" | sha256sum -c -
    echo "b6413e364efd04f3c92ec8c17747e3c4adc20157c2ef1c5d019a26d944a46df8  websockify.tar.gz" | sha256sum -c -
    mkdir -p /usr/share/novnc /usr/local/lib/websockify
    tar -xzf novnc.tar.gz -C /usr/share/novnc --strip-components=1 \
      noVNC-1.7.0/core noVNC-1.7.0/vendor noVNC-1.7.0/LICENSE.txt noVNC-1.7.0/docs
    tar -xzf websockify.tar.gz -C /usr/local/lib/websockify --strip-components=1 \
      websockify-0.13.0/websockify websockify-0.13.0/COPYING
    printf "%s\n" "#!/bin/sh" "cd /usr/local/lib/websockify || exit 1" "exec python3 -m websockify \"\$@\"" > /usr/bin/websockify
    chmod 755 /usr/bin/websockify
    test -f /usr/share/novnc/core/rfb.js
    /usr/bin/websockify --help >/dev/null
    rm -f novnc.tar.gz websockify.tar.gz'
}

setup_void() {
  # Feed the shared ticker package counts from XBPS while keeping its full
  # transcript in setup.log. Download, unpack and configure each count once.
  rm -f "$ROOT/tmp/.oadx-xbps" || return 1
  cat > "$ROOT/tmp/.oadx-xbps" <<'XBPS' || return 1
set -o pipefail
stdbuf -oL xbps-install -c /tmp/.oadx-xbps-cache -y "$@" 2>&1 | awk '
  { print; fflush() }
  / packages? will be (installed|updated|downloaded):/ {
    total += ($5 == "downloaded:" ? $1 : 2 * $1)
  }
  /: (verifying RSA signature|unpacking |configuring )/ && total {
    name = $1
    sub(/-[0-9][^:]*:$/, "", name)
    if (++done < total) {
      printf "pmstatus:%s:%d.0:install\n", name, int(done*100/total) > "/tmp/.oadx-apt-status"
      fflush()
    }
  }'
XBPS
  # A separate download cache lets Retry reuse a partial transaction and
  # lets a successful install reclaim its space without touching user files.
  _void_sync='xbps-install -c /tmp/.oadx-xbps-cache -Syu xbps'
  if [ ! -f .stamp-desktop ]; then
    # A rolling release. The image's XBPS must update itself separately
    # before it accepts the transaction to bring the base system current.
    state apt-update 32 apt-update
    run_guest "$_void_sync" || return 1
    void_install desktop 35 -u || return 1
    # xfce4's meta-package also brings in a seat manager, screensaver and
    # hardware services. Only the X11 session components run under proot.
    void_install desktop 45 xfce4-appfinder xfce4-panel xfce4-session xfce4-settings \
      xfdesktop xfwm4 xfce4-terminal Thunar mousepad dbus dbus-x11 xset xsetroot \
      xrandr xrdb xkbcomp xkeyboard-config font-misc-misc tigervnc arc-theme \
      adwaita-icon-theme cantarell-fonts dejavu-fonts-ttf python3 pulseaudio \
      pulseaudio-utils pavucontrol xfce4-pulseaudio-plugin curl || return 1
    step_begin desktop 85 installing:noVNC
    void_viewer || return 1
    # All three images include OpenSSH, with sftp-server in libexec.
    # A relative link lets LinuxRemote see it from outside proot as well.
    run_guest 'xbps-reconfigure -a && dbus-uuidgen --ensure &&
      mkdir -p /usr/lib/openssh &&
      ln -sf ../../libexec/sftp-server /usr/lib/openssh/sftp-server &&
      test -x /usr/lib/openssh/sftp-server && test -x /usr/sbin/sshd &&
      test -x /usr/bin/Xvnc && test -x /usr/bin/vncpasswd &&
      test -x /usr/bin/startxfce4' || return 1
    touch .stamp-ssh .stamp-desktop || return 1
    step_end
  elif [ "$(cat apps.done 2>/dev/null)" != "$APPS_SEL" ]; then
    # Add apps may run months after the original install.
    run_guest "$_void_sync" || return 1
  fi

  for _void_app in git nodejs gimp firefox chromium; do
    wants "$_void_app" || continue
    run_guest "test \"\$(xbps-query -p state $_void_app 2>/dev/null)\" = installed" && continue
    void_install "$_void_app" 89 "$_void_app" || return 1
  done
  # XBPS ships absolute links for Firefox, npm and GIMP. Keep the same
  # targets but make them readable by the Android app's installed checks.
  # shellcheck disable=SC2016
  run_guest 'xbps-reconfigure -a || exit 1
    for bin in /usr/bin/firefox /usr/bin/npm /usr/bin/gimp; do
      target=$(readlink "$bin") || continue
      case "$target" in /usr/*) ln -sf "../${target#/usr/}" "$bin" || exit 1 ;; esac
    done
    rm -rf /tmp/.oadx-xbps-cache /tmp/.oadx-xbps'
}
