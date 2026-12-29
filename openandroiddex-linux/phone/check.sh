#!/bin/sh
# check.sh TRIPLET FILE -- is this a program that Void, Debian 12 and Ubuntu 24.04 can start? The
# link step has seen every function in Debian 12's own libraries, the oldest of the three. What it
# does not see is looked at here: the versions the C library has, the libraries it asks for (each
# has to be one that GTK brings along), its size, and that nothing of this place is left in it.
# oadx-stage may ask for two libraries of X11 and nothing else: it is to stay small in memory.
set -eu
T=$1 F=$2
case ${F##*/} in oadx-stage) most=100000 ;; *) most=1000000 ;; esac
dump="$T-objdump"
bad() { echo "check: $F: $*" >&2; exit 1; }

newest=$($dump -T "$F" | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -1)
[ "$(printf '%s\n' "$newest" GLIBC_2.36 | sort -V | tail -1)" = GLIBC_2.36 ] || bad "needs $newest"

for l in $($dump -p "$F" | awk '$1 == "NEEDED" { print $2 }'); do
  case ${F##*/}:$l in
    *:libc.so.6 | *:libm.so.6 | *:ld-linux*.so.* | *:libgcc_s.so.1) ;;
    oadx-stage:libxcb.so.1 | oadx-stage:libxcb-render.so.0) ;;
    oadx-stage:*) bad "asks for $l" ;;
    *:libgtk-3.so.0 | *:libgdk-3.so.0 | *:libgdk_pixbuf-2.0.so.0 | *:libcairo.so.2) ;;
    *:libpango-1.0.so.0 | *:libpangocairo-1.0.so.0 | *:libatk-1.0.so.0) ;;
    *:libglib-2.0.so.0 | *:libgobject-2.0.so.0 | *:libgio-2.0.so.0) ;;
    *) bad "asks for $l" ;;
  esac
done

size=$(stat -c %s "$F")
[ "$size" -lt $most ] || bad "$size bytes are too many"
! grep -q -e '/phone/src' -e '/phone/stage' -e '/tmp/one' "$F" || bad "a path of the build is in it"
echo "$(file -b "$F" | cut -d, -f1-2): $size bytes, needs $newest"
