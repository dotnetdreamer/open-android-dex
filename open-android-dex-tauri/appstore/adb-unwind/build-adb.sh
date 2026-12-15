#!/bin/bash
# build-adb.sh <adb from platform-tools> <folder>
# Puts an adb without private API, and the library it needs, into <folder>.
# Both are signed ad hoc here; appstore.sh signs them for the store.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
SRC="$1"; OUT="$2"; TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
xcrun clang -dynamiclib -O2 -Wall -Wextra -Werror -arch arm64 -arch x86_64 -mmacosx-version-min=11.0 \
  -install_name @loader_path/libadbunwind.dylib -compatibility_version 1.0 -current_version 1.0 \
  "$HERE/adbunwind.c" -o "$TMP/libadbunwind.dylib"
/usr/bin/python3 "$HERE/patch-adb.py" "$SRC" "$TMP/adb"
chmod 755 "$TMP/adb" "$TMP/libadbunwind.dylib"
codesign --force --sign - "$TMP/libadbunwind.dylib" "$TMP/adb"
mv -f "$TMP/libadbunwind.dylib" "$OUT/libadbunwind.dylib"
mv -f "$TMP/adb" "$OUT/adb"
