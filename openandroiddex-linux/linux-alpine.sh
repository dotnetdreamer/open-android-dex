# Sourced by linux-setup.sh after extracting Alpine's minirootfs. Its signed
# main and community repositories already contain the complete viewer stack.

alpine_add() { # step percent package...
  _apk_id=$1
  step_begin "$1" "$2" "installing:$1"
  shift 2
  # Alpine's ash has pipefail. Keep apk's transcript in setup.log, translating
  # only its progress fd ("bytes/total install") for the shared step ticker.
  # Only the constant package lists below are passed to this guest shell.
  run_guest "set -o pipefail
    apk add --progress-fd 3 $* 3>&1 1>&2 |
      awk -F'[/ ]' '\$2 > 0 {
        p = int(100 * \$1 / \$2)
        if (p != last) {
          printf \"pmstatus:$_apk_id:%d.0:install\\n\", p
          fflush()
          last = p
        }
      }' >/tmp/.oadx-apt-status" || {
    note "Alpine: apk add failed for $_apk_id"
    return 1
  }
  step_end
}

# Alpine puts the OpenSSH helper under ssh/. LinuxRemote expects openssh/.
alpine_sftp_link() {
  run_guest 'mkdir -p /usr/lib/openssh &&
    ln -sf ../ssh/sftp-server /usr/lib/openssh/sftp-server &&
    test -x /usr/lib/openssh/sftp-server && test -x /usr/sbin/sshd'
}

# Remote access's server alone, for a Linux without a desktop (bare_ssh). With a
# desktop the step below brings the same two packages.
alpine_ssh() {
  alpine_add ssh 93 openssh-server openssh-sftp-server && alpine_sftp_link
}

# Without a desktop, Alpine is its minirootfs as it comes: busybox, apk and the
# certificates, about 9 MB. Only the package lists are fetched, so that the
# first `apk add` someone types finds something.
alpine_base() {
  [ -f .stamp-base ] && return 0
  state apt-update 40 apt-update
  run_guest 'apk update' || return 1
  touch .stamp-base
}

setup_alpine() {
  if [ "$DESKTOP" = 0 ]; then
    alpine_base || return 1
  elif [ ! -f .stamp-desktop ]; then
    state apt-update 32 apt-update
    run_guest 'apk update' || return 1
    alpine_add desktop 35 xfce4 xfce4-terminal dbus dbus-x11 xset xsetroot xrandr \
      font-misc-misc tigervnc novnc librsvg adwaita-icon-theme font-cantarell \
      pulseaudio pulseaudio-utils pavucontrol xfce4-pulseaudio-plugin \
      openssh-server openssh-sftp-server bash ca-certificates || return 1
    alpine_sftp_link || return 1
    run_guest 'test -x /usr/bin/Xvnc && test -x /usr/bin/vncpasswd &&
      test -x /usr/bin/startxfce4 && test -x /usr/bin/websockify &&
      test -f /usr/share/novnc/core/rfb.js && dbus-uuidgen --ensure' || return 1
    touch .stamp-ssh .stamp-desktop || return 1
  fi

  # A later Add apps pass skips the desktop above. Newly installed browsers
  # need the shared tuning pass even if the desktop was configured earlier.
  for _apk_app in git nodejs gimp firefox chromium; do
    wants "$_apk_app" || continue
    case "$_apk_app" in
      nodejs)
        [ -x rootfs/usr/bin/node ] && [ -x rootfs/usr/bin/npm ] && continue
        alpine_add nodejs 89 nodejs npm || return 1 ;;
      *)
        [ -x "rootfs/usr/bin/$_apk_app" ] && continue
        alpine_add "$_apk_app" 89 "$_apk_app" || return 1
        case "$_apk_app" in firefox|chromium) rm -f .stamp-browser-tune ;; esac ;;
    esac
  done
  return 0
}
