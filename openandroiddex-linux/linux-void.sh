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
_void_get='curl -fsSL --retry 3 -o' _void_env=
void_viewer() {
  run_guest "$_void_env"'set -e
    cd /tmp
    '"$_void_get"' novnc.tar.gz https://codeload.github.com/novnc/noVNC/tar.gz/refs/tags/v1.7.0
    '"$_void_get"' websockify.tar.gz https://codeload.github.com/novnc/websockify/tar.gz/refs/tags/v0.13.0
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
# images come with OpenSSH, so there is nothing to fetch. Except for a small
# Linux: the tools of its image are as old as the image, and that will do for
# all of them but the one that others talk to.
void_ssh() {
  if [ "$SMALL" = 1 ]; then
    run_guest "$_void_sync && xbps-install -c /tmp/.oadx-xbps-cache -y openssh
      rc=\$?; rm -rf /tmp/.oadx-xbps-cache; exit \$rc" || return 1
  fi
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

# ── a small Linux: a screen for one program ───────────────────────────────
# LINUX_SESSION=small (see linux-setup.sh): an X server, GTK, and what these two
# load. Void cuts its packages for whole desktops. Asked for the plain way they
# bring 62 MB of updates and 110 MB more, in 9,000 files, and under PRoot it is
# the number of files that takes the time. Three things are different here, and
# they leave 54 MB and 2,000 files (Void's aarch64 packages of 2026-12-26):
#
#   1. A package that no program here loads anything from stays out (ignorepkg).
#      Xvnc, for one, shares its package with a viewer, and the viewer wants
#      FFmpeg with all its codecs. XBPS goes by the libraries a package names as
#      well, whichever of its files wants them, so for those an empty package of
#      our own stands in (oadx-small), and the files that do want them are not
#      unpacked.
#   2. What nobody reads is not unpacked (noextract): translations in a Linux
#      that speaks English, manuals without the program to show them, icons that
#      GTK carries itself.
#   3. The image keeps its tools as they came. XBPS updates itself, the C library
#      and OpenSSL, for it goes no further without, and the C++ library comes
#      with Xvnc. The rest is as good as it was.
#
# Void moves on every day, so nothing here is taken for granted: what the
# programs really find is looked at afterwards (void_small_whole), and the long
# way is always there (void_long_way). "Add a desktop" undoes all three.
_void_small='tigervnc xkbcomp xkeyboard-config xset dbus gtk+3 arc-theme
  adwaita-icon-theme dejavu-fonts-ttf python3 libstdc++'

# What these transactions need, all in /tmp/.oadx-small. The rules lie in a
# folder that XBPS is only pointed at here (-C): what somebody installs later
# comes whole.
void_small_parts() {
  _void_d=$ROOT/tmp/.oadx-small
  rm -rf "$_void_d" || return 1
  mkdir -p "$_void_d/xbps.d" "$_void_d/empty" || return 1
  # That folder takes the place of /etc/xbps.d, and a mirror may stand in there.
  for _f in rootfs/etc/xbps.d/*.conf; do
    [ ! -f "$_f" ] || cp "$_f" "$_void_d/xbps.d/" || return 1
  done
  cat > "$_void_d/xbps.d/oadx-small.conf" <<'CONF' || return 1
noextract=/usr/share/locale/*
noextract=/usr/share/man/*
noextract=/usr/share/doc/*
noextract=/usr/share/themes/Arc*
noextract=!/usr/share/themes/Arc/gtk-3.0/*
noextract=!/usr/share/themes/Arc-Dark/gtk-3.0/*
noextract=/usr/share/icons/*
noextract=!/usr/share/icons/Adwaita/cursors/*
noextract=!/usr/share/icons/Adwaita/*.theme
noextract=/usr/share/X11/locale/*
noextract=!/usr/share/X11/locale/*.dir
noextract=!/usr/share/X11/locale/locale.alias
noextract=!/usr/share/X11/locale/C/*
noextract=!/usr/share/X11/locale/en_US.UTF-8/*
noextract=/usr/share/fonts/TTF/DejaVu*
noextract=!/usr/share/fonts/TTF/DejaVuSans.ttf
noextract=!/usr/share/fonts/TTF/DejaVuSans-Bold.ttf
noextract=!/usr/share/fonts/TTF/DejaVuSansMono.ttf
noextract=/usr/share/gtk-3.0/emoji/*
noextract=/usr/bin/vncviewer
noextract=/usr/bin/x0vncserver
noextract=/usr/lib/gtk-3.0/*/printbackends/libprintbackend-cups.so
noextract=/usr/lib/gdk-pixbuf-2.0/*/loaders/libpixbufloader-tiff.so
noextract=/usr/lib/libharfbuzz-icu.so*
noextract=/usr/lib/libgnutls-dane.so*
ignorepkg=perl
ignorepkg=xauth
ignorepkg=fltk
ignorepkg=libunbound
ignorepkg=libcolord
ignorepkg=libcups
ignorepkg=tiff
ignorepkg=dbus-x11
ignorepkg=librsvg
ignorepkg=shared-mime-info
ignorepkg=gtk-update-icon-cache
ignorepkg=gnome-themes-extra
ignorepkg=gtk-engine-murrine
ignorepkg=font-util
CONF
  # The names of these carry a number, and it goes up with the years.
  _n=6
  while [ $_n -le 15 ]; do
    printf 'ignorepkg=%s\n' "libavcodec$_n" "libavutil$_n" "libswscale$_n" || return 1
    _n=$((_n + 1))
  done >> "$_void_d/xbps.d/oadx-small.conf"
  _n=78
  while [ $_n -le 95 ]; do
    printf 'ignorepkg=%s\n' "libicu$_n" || return 1
    _n=$((_n + 1))
  done >> "$_void_d/xbps.d/oadx-small.conf"

  # Installs the packages named, or whatever else the options ask for. 0: they
  # are in. 3: XBPS finds no way to put them together, and a second try will not
  # find one either. Anything else: it broke off.
  cat > "$_void_d/install" <<'INSTALL' || return 1
set -o pipefail
cd /tmp/.oadx-small || exit 1
cache=/tmp/.oadx-xbps-cache

# A dry run says what is to come, from where, and how much. A name Void does not
# know any more is left out: ./whole sees afterwards whether anything is missing.
until xbps-install -c $cache -n "$@" > plan 2> plan.err; do
  gone=$(sed -n "s/.*Package '\(.*\)' not found in repository pool.*/\1/p" plan.err | head -n 1)
  names=()
  for name; do [ "$name" = "$gone" ] || names+=("$name"); done
  if [ -z "$gone" ] || [ ${#names[@]} = $# ]; then cat plan plan.err; exit 3; fi
  echo "There is no package $gone any more: going on without it"
  set -- "${names[@]}"
done

# XBPS asks for one small file after the other and waits for the server each
# time. Four at a time bring the same files in half the time. This is only to
# have them there: XBPS checks every one, and fetches what is missing itself.
mkdir -p $cache && cd $cache || exit 1
n=0 all=1 lists=()
while read -r size url; do
  for f in "$url" "$url.sig2"; do
    [ -s "${f##*/}" ] || lists[n % 4]+="$f "
  done
  all=$((all + size / 1024))
  n=$((n + 1))
done < <(awk '$2 != "configure" && $4 ~ /^http/ { print $NF, $4 "/" $1 "." $3 ".xbps" }' \
  /tmp/.oadx-small/plan | sort -rn)
had=$(du -sk . | cut -f 1) got=0 still=0
# In XBPS's own words, for the app looks at the last line of the log to know
# that something is being fetched (LinkStall).
echo "[*] Downloading packages: $n, four at a time"
# shellcheck disable=SC2086
for list in "${lists[@]}"; do xbps-fetch $list > /dev/null 2>&1 & done
# Nothing is written while nothing comes: the app ends a run in which no file
# changes for three minutes. A connection that has died is given up long before
# that, and XBPS goes on with what is there.
while [ -n "$(jobs -r)" ]; do
  now=$(($(du -sk . | cut -f 1) - had))
  if [ $now != $got ]; then
    got=$now still=0
    pct=$((got * 33 / all))
    echo "dlstatus:desktop:$((pct < 33 ? pct : 33)).0:install" >> /tmp/.oadx-apt-status
  elif [ $((++still)) = 45 ]; then
    kill $(jobs -p) 2> /dev/null
  fi
  sleep 1
done

stdbuf -oL xbps-install -c $cache -y "$@" 2>&1 | awk -v n=$n '
  /it matches a noextract pattern/ { next }
  { print; fflush() }
  /: (unpacking |configuring )/ && ++done < 2 * n {
    name = $1
    sub(/-[0-9][^:]*:$/, "", name)
    printf "pmstatus:%s:%d.0:install\n", name, 33 + int(done * 67 / (2 * n)) >> "/tmp/.oadx-apt-status"
    fflush()
  }'
INSTALL

  # Whether the programs find their libraries, every one and new enough. XBPS
  # goes by the numbers of packages, and by those Xvnc was content with the C++
  # library of the image, which it was not. 0: they do. 1: they do not, and the
  # packages to update are printed. 2: something is missing altogether.
  cat > "$_void_d/whole" <<'WHOLE' || return 1
gaps=$(for f in /usr/bin/Xvnc /usr/bin/vncpasswd /usr/bin/xkbcomp /usr/bin/xset \
    /usr/bin/dbus-daemon /usr/bin/python3 /usr/lib/libgtk-3.so.0 \
    /usr/lib/gdk-pixbuf-2.0/*/loaders/*.so; do
  if [ -e "$f" ]; then ldd -r "$f" 2>&1; else echo "$f: not found"; fi
done | grep 'not found\|undefined symbol')
[ -n "$gaps" ] || exit 0
echo "$gaps" >&2
old=$(echo "$gaps" | sed -n 's|^[^ ]*: \(/[^:]*\): version .* not found.*|\1|p' | sort -u)
[ -n "$old" ] || exit 2
for f in $old; do xbps-query -o "$(readlink -f "$f")"; done | sed 's/-[^-]*: .*//' | sort -u
exit 1
WHOLE

  # The empty package: it says it has the libraries that only files left out
  # above want, by the numbers they have now and may have later.
  #
  # And two of XBPS's triggers rest until the packages are in. One compiles all
  # of Python's library, twice, 1,100 files of which the viewer's proxy wants a
  # tenth, and Python does that by itself. The other makes lists of the fonts
  # for X, which nobody here asks for, and the cache of the fonts a second time,
  # with the two seconds that fc-cache sleeps each time.
  run_guest 'set -e
    cd /tmp/.oadx-small
    libs="libcups.so.2 libcolord.so.2 libcolord.so.3"
    for n in 3 4 5; do libs="$libs libfltk.so.1.$n libfltk_images.so.1.$n"; done
    for n in 6 7 8; do libs="$libs libtiff.so.$n"; done
    for n in 8 9 10 11 12; do libs="$libs libunbound.so.$n"; done
    for n in $(seq 58 70); do libs="$libs libavcodec.so.$n libavutil.so.$n"; done
    for n in $(seq 6 16); do libs="$libs libswscale.so.$n"; done
    for n in $(seq 78 95); do libs="$libs libicuuc.so.$n"; done
    xbps-create -q -A noarch -n oadx-small-1_1 --shlib-provides "$libs" \
      -s "Stands in for libraries that nothing in a small Linux loads" empty
    xbps-rindex -a "$PWD"/oadx-small-1_1.noarch.xbps
    cd /usr/libexec/xbps-triggers
    for t in pycompile x11-fonts; do
      [ -e $t ] && [ ! -e $t.oadx ] || continue
      mv $t $t.oadx
      printf "#!/bin/sh\nexit 0\n" > $t
      chmod 755 $t
    done'
}

# A small Linux that has never been ready, picked up again after a run that was
# killed or failed. Nobody but this setup has ever been in it (a new image takes
# the place of everything), so what such a run has left is nobody's. Two things
# are cured by no second try (both seen):
#   the lock on the list of accounts. The kill comes between the steps in which
#     PRoot makes a hard link, and what is left can be neither opened nor made
#     anew: D-Bus never got its account, and the setup ended there, Retry after
#     Retry. The names are those of the tool that makes accounts, and all that
#     such a file holds is the number of the program that made it
#   XBPS, or the C library, cut off in the middle of its own update. Nothing
#     starts any more then, and only a new image helps. The app fetches one
#     when the stamps are not there, if there is room for it: so what is dead
#     goes now, and not when the new one is unpacked.
void_small_resume() {
  for _f in passwd group shadow gshadow; do
    rm -f rootfs/etc/$_f.lock rootfs/etc/$_f.[0-9]* rootfs/etc/.proot.l2s.$_f.[0-9]*
  done
  rm -f tmp/.xbps-script-*
  run_guest 'for x in install query reconfigure fetch uhelper; do xbps-$x -V || exit 1; done' >/dev/null \
    && return 0
  note "Void: this Linux does not run any more, the next try begins with a new image"
  rm -f .stamp-*
  rm -rf rootfs
  return 1
}

# The two triggers from above work again.
void_triggers_back() {
  run_guest 'cd /usr/libexec/xbps-triggers || exit 1
    for t in *.oadx; do [ ! -e "$t" ] || mv "$t" "${t%.oadx}" || exit 1; done'
}

# As void_install, with ./install from above: returns what that returns.
void_quick() { # step percent xbps-install arguments...
  _void_step=$1
  step_begin "$1" "$2" "installing:$1"
  shift 2
  run_guest "bash /tmp/.oadx-small/install $*"
  _rc=$?
  [ $_rc = 0 ] || note "Void: installing $_void_step ended with $_rc"
  step_end
  return $_rc
}

# See ./whole above.
void_small_whole() {
  for _void_try in 1 2 3; do
    _void_old=$(run_guest 'bash /tmp/.oadx-small/whole')
    case $? in 0) return 0 ;; 1) ;; *) return 1 ;; esac
    note "Void: too old for the programs of today:" $_void_old
    void_quick desktop 80 -C /tmp/.oadx-small/xbps.d $_void_old || return 1
  done
  return 1
}

# For the day Void has changed too much for the short way: everything of today,
# and every package with all it asks for.
void_long_way() {
  note "Void: the short way does not fit any more, taking the long one"
  void_triggers_back || return 1
  void_quick desktop 35 -u || return 1
  void_quick desktop 45 -f $_void_small gnutls gdk-pixbuf libharfbuzz || return 1
  void_small_whole
}

# GLib knows a file by its name and its first bytes from a list that its own
# package of 5 MB makes with a library of 40 MB. gdk-pixbuf asks that list
# before it opens any picture, so here is the part of it with pictures in it.
void_small_mime() {
  mkdir -p rootfs/usr/local/share/mime || return 1
  cat > rootfs/usr/local/share/mime/globs2 <<'GLOBS' || return 1
50:image/png:*.png
50:image/jpeg:*.jpg
50:image/jpeg:*.jpeg
50:image/jpeg:*.jpe
50:image/gif:*.gif
50:image/bmp:*.bmp
50:image/webp:*.webp
50:image/heif:*.heic
50:image/heif:*.heif
50:video/mp4:*.mp4
50:video/3gpp:*.3gp
50:audio/mpeg:*.mp3
50:audio/mp4:*.m4a
50:audio/AMR:*.amr
50:text/vcard:*.vcf
50:text/plain:*.txt
50:application/pdf:*.pdf
GLOBS
  # "MIME-Magic", then for each kind the place, the length in two bytes, and
  # the bytes that stand there.
  run_guest 'printf "MIME-Magic\000\n[50:image/png]\n>0=\000\004\211PNG\n[50:image/jpeg]\n>0=\000\003\377\330\377\n[50:image/gif]\n>0=\000\004GIF8\n[50:image/bmp]\n>0=\000\002BM\n" \
      > /usr/local/share/mime/magic'
}

void_small() {
  # Neither curl nor NumPy is here, and websockify says so of the latter.
  _void_get='xbps-fetch -o' _void_env='export PYTHONWARNINGS=ignore; '
  # From here on a desktop has to bring back what is left out, and that too when
  # this run does not come to its end.
  echo "Parts of the packages of this Linux are left out, see void_small in linux-void.sh" \
    > rootfs/etc/oadx-small || return 1
  if [ ! -f .stamp-desktop ]; then
    state apt-update 32 apt-update
    void_small_parts || return 1
    run_guest "xbps-install -C /tmp/.oadx-small/xbps.d -c /tmp/.oadx-xbps-cache -Syu xbps" || return 1
    void_quick desktop 45 -C /tmp/.oadx-small/xbps.d -R /tmp/.oadx-small oadx-small $_void_small
    case $? in
      0) void_small_whole || void_long_way || return 1 ;;
      3) void_long_way || return 1 ;;
      *) return 1 ;;
    esac
    void_triggers_back || return 1
    step_begin desktop 85 installing:noVNC
    void_viewer || return 1
    void_small_mime || return 1
    run_guest 'xbps-reconfigure -a && mkdir -p /var/lib/dbus && dbus-uuidgen --ensure' || return 1
    rm -rf tmp/.oadx-small
    touch .stamp-desktop || return 1
    step_end
    return 0
  fi
  # An "Add a desktop" that broke off, and was given up, can have left a package
  # half unpacked, and it may be one of those that the screen needs.
  _void_half=$(run_guest 'xbps-query -l | sed -n "/^ii /!s/^.. \([^ ]*\)-[^- ]* .*/\1/p"') || return 1
  if [ -n "$_void_half" ]; then
    # Without a network too: what was half unpacked had been fetched before.
    run_guest "$_void_sync" || note "Void: the package lists could not be refreshed - carrying on with the ones here"
    void_install desktop 45 -f $_void_half || return 1
    step_end
  elif [ "$(cat apps.done 2>/dev/null)" != "$APPS_SEL" ]; then
    # Add apps may run months after the original install.
    run_guest "$_void_sync" || note "Void: the package lists could not be refreshed - carrying on with the ones here"
  fi
}

# "Add a desktop" on a small Linux: the packages of which something was left
# out, on one line, for they have to come once more.
void_lacking() {
  run_guest 'cd /var/db/xbps && grep -o "<string>/[^<]*" .*-files.plist | {
      had=
      while IFS= read -r l; do
        p=${l%%-files.plist:*}
        [ "$p" != "$had" ] || continue
        f=/${l#*<string>/}
        [ -e "$f" ] || [ -L "$f" ] || { had=$p; printf "%s " "${p#.}"; }
      done
    }'
}

# And what stood in for the rest goes, now that the rest is there.
void_small_gone() {
  rm -f rootfs/usr/local/share/mime/globs2 rootfs/usr/local/share/mime/magic \
    rootfs/usr/local/etc/xdg/gtk-3.0/settings.ini || return 1
  ! void_has oadx-small || run_guest 'xbps-remove -y oadx-small' || return 1
  rm -rf tmp/.oadx-small rootfs/etc/oadx-small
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
  # .stamp-base: a Linux without a desktop, and somebody uses it.
  if [ "$SMALL" = 1 ] && [ "$EXTRACTED_NOW" = 0 ] && [ ! -f .stamp-desktop ] && [ ! -f .stamp-base ]; then
    void_small_resume || return 1
  fi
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
  elif [ "$SMALL" = 1 ]; then
    void_small || return 1
  elif [ ! -f .stamp-desktop ] || [ -f rootfs/etc/oadx-small ]; then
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
    # "Add a desktop" on a small Linux, or on one that was given up half way:
    # what was left out of it comes as well.
    _void_again=
    [ ! -f rootfs/etc/oadx-small ] || _void_again="-f xbps-triggers $(void_lacking)" || return 1
    void_install desktop 45 $_void_again xfce4-appfinder xfce4-panel xfce4-session xfce4-settings \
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
    [ ! -f rootfs/etc/oadx-small ] || void_small_gone || return 1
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
  if [ "$XFCE" = 1 ] && ! void_has mesa-dri; then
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
