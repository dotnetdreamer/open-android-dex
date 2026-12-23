#!/system/bin/sh
# linux-run.sh term|start|keep -- a Linux installed without a desktop, at work.
# POSIX sh for toybox /system/bin/sh, like linux-rt.sh, whose rules it follows.
#
#   term    root's own shell, on the terminal this script was started on
#   start   the program the user asked to keep running: /root/start.sh
#   keep    the parent of every "start": one line in, one run
#
# There is no session to bring up here, no X server and no sound: a guest with
# no desktop runs what its user runs and nothing else. One proot per terminal
# and one for the program, so closing a terminal can never take the server with
# it (a proot that ends takes everything under it along).
#
# Started by the app's LinuxPty, which makes this script a session leader before
# it runs, on a terminal of its own for "term", so there is no setsid step as in
# linux-rt.sh. The proot is exec'd under the same pid: the pid the app was given
# is the proot's.
#
# No --kill-on-exit: something put in the background from a shell ("node x &",
# then exit) stays, as it does on any Linux. The proot ends with the last
# process under it, and the app closes them all by asking the proot (SIGQUIT).
#
# Environment (all from LinuxHeadless):
#   LINUX_ROOT        the container (filesDir/linux)
#   LINUX_PROC_STAT   a stand-in for /proc/stat, for a phone that hides its own
#   LINUX_LOG         keep: the file the program prints to
#   LINUX_KERNEL, LINUX_PROOT, PROOT_LOADER, PROOT_LOADER_32, LINUX_STORAGE,
#   LINUX_SHARED, LINUX_SETSID_WAIT      exactly as for linux-rt.sh

ROOT=${LINUX_ROOT:-/data/local/tmp/linux}
MODE=$1
TOLD=$2
case "$MODE" in
  term|start|keep) ;;
  *) echo "linux-run.sh: term, start or keep, not '$MODE'"; exit 2 ;;
esac

# Android sorts an app's processes into groups, some of which have a phone's few
# small cores only, and moves the app from one to the other as its windows come
# and go. It never moves what the app has started: that stays for good in the
# group it was born in. So the app does not start the program itself each time.
# It starts this once, while its window is in front, and a server that fails in
# the night is started again from here, on the cores it had.
#
# A line on this script's input is a run, and "pid N" then "end CODE" the
# answer, on its output. The run is not put in the background, although that
# would give its pid away at once: a shell has everything it puts there ignore
# SIGINT and SIGQUIT, and the server and what it starts would inherit that.
# The end of the input is the end of this, once what it runs has ended.
#
# Each run is a session of its own (setsid), so that it can be ended whole. -w is
# for Android 11, whose setsid leaves the run to a child: without it "end" would
# be said at once, and the app would start the program again and again.
if [ "$MODE" = keep ]; then
  SETSID=
  [ -x /system/bin/setsid ] && SETSID="/system/bin/setsid $LINUX_SETSID_WAIT"
  while read -r go; do
    $SETSID /system/bin/sh "$0" start told 3>&1 </dev/null >>"$LINUX_LOG" 2>&1
    echo "end $?"
  done
  exit 0
fi
# Before anything that could take its time, so that the app can end that too. It
# stays the pid of the program's proot, which is exec'd below.
[ "$TOLD" = told ] && echo "pid $$" >&3 && exec 3>&-

# `[ -d ]` first: each of these is a process started for a folder that has been
# there since the first run, and this script is what a new terminal waits for.
for d in "$ROOT/tmp" "$ROOT/shm" "$ROOT/pci/devices"; do
  [ -d "$d" ] || mkdir -p "$d" 2>/dev/null
done

PROOT=${LINUX_PROOT:-$ROOT/proot/root/bin/proot}
NOSECCOMP=
[ -f "$ROOT/noseccomp" ] && read -r NOSECCOMP < "$ROOT/noseccomp"
[ "$NOSECCOMP" = 1 ] && export PROOT_NO_SECCOMP=1
export PROOT_LOADER=${PROOT_LOADER:-$ROOT/proot/root/libexec/proot/loader}
export PROOT_LOADER_32=${PROOT_LOADER_32:-$ROOT/proot/root/libexec/proot/loader32}
export PROOT_TMP_DIR=$ROOT/tmp

# The storage binds of the desktop, in the same places, so that adding a desktop
# later moves nothing a server was told. Guarded the same way, because proot takes
# a -b source it cannot use as fatal. The mount point is made here and not left
# to proot: see linux-ssh.sh.
STORAGE=${LINUX_STORAGE:-/sdcard}
STORAGE_BIND=
[ -r "$STORAGE" ] && STORAGE_BIND="-b $STORAGE:/root/storage"
SHARED=${LINUX_SHARED:-}
SHARED_AT=/root/Desktop/LinuxOnDeX
SHARED_BIND=
if [ -n "$SHARED" ]; then
  [ -d "$SHARED" ] || mkdir -p "$SHARED" 2>/dev/null
  if [ -w "$SHARED" ]; then
    [ -d "$ROOT/rootfs$SHARED_AT" ] || mkdir -p "$ROOT/rootfs$SHARED_AT" 2>/dev/null
    SHARED_BIND="-b $SHARED:$SHARED_AT"
  fi
fi
# The desktop's empty PCI bus, for the reason it has one: see linux-rt.sh.
PCI_BIND=
[ -d "$ROOT/pci/devices" ] && PCI_BIND="-b $ROOT/pci:/sys/bus/pci"
# Android hides /proc/stat from apps, and that is where Node.js counts the cores
# from: os.cpus() is an empty list without it, and a server that starts one
# worker per core starts none. The app writes the stand-in (one line per core);
# a phone that still shows its own keeps its own.
STAT_BIND=
if [ -n "$LINUX_PROC_STAT" ] && [ -r "$LINUX_PROC_STAT" ] && ! [ -r /proc/stat ]; then
  STAT_BIND="-b $LINUX_PROC_STAT:/proc/stat"
fi

set -- ${LINUX_KERNEL:+-k "$LINUX_KERNEL"} -0 --link2symlink -r "$ROOT/rootfs" \
  -b /dev -b /proc -b /sys -b "$ROOT/tmp:/tmp" -b "$ROOT/shm:/dev/shm" \
  $STORAGE_BIND $SHARED_BIND $PCI_BIND $STAT_BIND -w /root
GUEST_PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin

if [ "$MODE" = term ]; then
  # Root's shell as the guest has it, so that `chsh` counts. Read with the
  # shell's own words: no process to start for one line of a small file.
  SHELL_=
  if [ -r "$ROOT/rootfs/etc/passwd" ]; then
    while IFS=: read -r name _ _ _ _ _ sh; do
      [ "$name" = root ] && { SHELL_=$sh; break; }
    done < "$ROOT/rootfs/etc/passwd"
  fi
  case "$SHELL_" in /*) ;; *) SHELL_=/bin/sh ;; esac
  # --tcsetsf2tcsetsw: Android forbids an app the one terminal call a password
  # prompt makes (TCSETSF); this proot turns it into the one it allows.
  # The shell is tested inside, where a link leads where the guest means it to.
  # The sh around it stays for one line: when the shell ends it says so to the
  # terminal (Term.java reads it), which nothing else would. The proot stays up
  # for whatever the shell left in the background, and so does the terminal.
  exec "$PROOT" --tcsetsf2tcsetsw "$@" /usr/bin/env -i HOME=/root USER=root LOGNAME=root \
    SHELL="$SHELL_" TERM=xterm-256color COLORTERM=truecolor LANG=C.UTF-8 PATH="$GUEST_PATH" \
    /bin/sh -c '[ -x "$SHELL" ] || SHELL=/bin/sh; "$SHELL" -l; printf "\033]oadx;exit;%s\007" "$?"'
fi

# The program. A login shell, so it finds what a terminal finds (PATH, and
# whatever /etc/profile and ~/.profile set). The file runs by its own first
# line, as it would from a terminal, and the way it ended is left for the app:
# a program that puts itself in the background ends this shell at once and
# leaves the proot running, which looks the same as one that is still starting.
rm -f "$ROOT/tmp/.oadx-start"
exec "$PROOT" "$@" /usr/bin/env -i HOME=/root USER=root LOGNAME=root \
  TERM=dumb LANG=C.UTF-8 PATH="$GUEST_PATH" \
  /bin/sh -lc 'cd /root; if [ -x /root/start.sh ]; then /root/start.sh; else /bin/sh /root/start.sh; fi
s=$?; echo "$s" > /tmp/.oadx-start; exit "$s"'
