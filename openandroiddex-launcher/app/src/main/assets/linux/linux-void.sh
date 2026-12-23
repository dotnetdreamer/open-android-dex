# Sourced by linux-setup.sh after extracting the official Void glibc image.
# XBPS uses its own architecture and signed repository from that image.

void_has() { # package
  run_guest "test \"\$(xbps-query -p state $1 2>/dev/null)\" = installed"
}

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

# LinuxRemote expects the OpenSSH helper under lib/openssh/, Void has it in
# libexec. A relative link, so that it leads there from outside proot as well.
void_sftp_link() {
  run_guest 'mkdir -p /usr/lib/openssh &&
    ln -sf ../../libexec/sftp-server /usr/lib/openssh/sftp-server &&
    test -x /usr/lib/openssh/sftp-server && test -x /usr/sbin/sshd'
}

# Remote access's server, for a Linux without a desktop (bare_ssh). All three
# images come with OpenSSH, so there is nothing to fetch.
void_ssh() {
  void_sftp_link
}

# Without a desktop, Void is its own image brought up to date. That step cannot
# be left out: XBPS installs nothing before it has updated itself, and on a
# rolling release a package of today expects the libraries of today.
void_base() {
  if [ ! -f .stamp-base ]; then
    state apt-update 32 apt-update
    run_guest "$_void_sync" || return 1
    void_install base 40 -u || return 1
    touch .stamp-base || return 1
    step_end
  elif [ "$(cat apps.done 2>/dev/null)" != "$APPS_SEL" ]; then
    # Add apps may run months after the original install.
    run_guest "$_void_sync" || note "Void: the package lists could not be refreshed - carrying on with the ones here"
  fi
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
  # A run that Android killed while XBPS configured packages leaves them
  # unpacked and not configured. When ca-certificates is one of them, its
  # store is left half rebuilt with no hashed links, and every download after
  # that fails its certificate check, Retry after Retry (Redmi 9A, low
  # memory, 2026-12-13). Finish them before anything is downloaded. A guest
  # with nothing left unconfigured has nothing to do here.
  run_guest 'xbps-reconfigure -a' || return 1
  # Void gives root dash, a shell with no line editing, history or Tab
  # completion, and the desktop's terminal and Remote access both start
  # root's shell (N55 and Redmi 9A, 2026-12-13). The image has bash.
  # Only the image's own /bin/sh is replaced, never a shell someone chose.
  # sed -i leaves the new file readable by its owner alone (N55), so the
  # usual mode is set back.
  run_guest 'test -x /bin/bash || exit 0
    grep -q "^root:[^:]*:0:0:[^:]*:[^:]*:/bin/sh\$" /etc/passwd || exit 0
    sed -i "s#^\(root:[^:]*:0:0:[^:]*:[^:]*\):/bin/sh\$#\1:/bin/bash#" /etc/passwd &&
    chmod 644 /etc/passwd' || return 1
  if [ "$DESKTOP" = 0 ]; then
    void_base || return 1
  elif [ ! -f .stamp-desktop ]; then
    # A rolling release. The image's XBPS must update itself separately
    # before it accepts the transaction to bring the base system current.
    state apt-update 32 apt-update
    run_guest "$_void_sync" || return 1
    void_install desktop 35 -u || return 1
    # xfce4's meta-package also brings in a seat manager, screensaver and
    # hardware services. Only the X11 session components run under proot.
    # mesa-dri is named because nothing here depends on it: without it Void
    # has only libglvnd, so no app can make a GL context and the session's
    # GPU probe reports "no GLX visual". Debian and Ubuntu get it with xfce4.
    void_install desktop 45 xfce4-appfinder xfce4-panel xfce4-session xfce4-settings \
      xfdesktop xfwm4 xfce4-terminal Thunar mousepad dbus dbus-x11 xset xsetroot \
      xrandr xrdb xkbcomp xkeyboard-config font-misc-misc tigervnc arc-theme \
      adwaita-icon-theme cantarell-fonts dejavu-fonts-ttf python3 pulseaudio \
      pulseaudio-utils pavucontrol xfce4-pulseaudio-plugin curl mesa-dri || return 1
    step_begin desktop 85 installing:noVNC
    void_viewer || return 1
    void_sftp_link || return 1
    run_guest 'xbps-reconfigure -a && dbus-uuidgen --ensure &&
      test -x /usr/bin/Xvnc && test -x /usr/bin/vncpasswd &&
      test -x /usr/bin/startxfce4' || return 1
    touch .stamp-ssh .stamp-desktop || return 1
    step_end
  elif [ "$(cat apps.done 2>/dev/null)" != "$APPS_SEL" ] || ! void_has mesa-dri; then
    # Add apps may run months after the original install.
    run_guest "$_void_sync" || note "Void: the package lists could not be refreshed - carrying on with the ones here"
  fi
  # The desktop is built from here on, and works. A failed run shuts it until
  # one succeeds, so neither the sync above nor mesa-dri below may fail one:
  # an update with no network failed in both, and a desktop that had worked
  # would not open again until the phone was back online (audit, 2026-12-14).
  # Each is noted, and the next setup pass asks again. A ticked app below
  # still ends the run when it fails, with its step named for the error
  # screen's Skip, as a browser does on Ubuntu and Debian.
  #
  # mesa-dri joined the list above after the first Void guests were built, and
  # that list runs once: .stamp-desktop keeps it shut from then on, so a guest
  # built before had no GL however many passes ran (audit, 2026-12-13). Asked
  # on every pass instead, after a sync, since Void is a rolling release.
  if [ "$DESKTOP" = 1 ] && ! void_has mesa-dri; then
    void_install desktop 88 mesa-dri || note "Void: mesa-dri not installed this time - the next setup pass asks again"
    step_end
  fi

  for _void_app in git nodejs gimp firefox chromium; do
    wants "$_void_app" || continue
    void_has "$_void_app" && continue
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
