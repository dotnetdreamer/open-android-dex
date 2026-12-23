#!/bin/sh
# Build libdexpty.so (dexpty.c) for the three ABIs LinuxOnDroid ships, into that
# app's own jniLibs: only its Linux without a desktop uses the library, and the
# desktop launcher goes without. The results are COMMITTED, like proot, so an
# APK build needs no NDK. Rebuild when dexpty.c changes.
#
#   ./build.sh        # any shell with the NDK, Git Bash on Windows included
#
# 16 KB-aligned like everything else the app ships, and API 26, its minSdk.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
if [ -z "${ANDROID_NDK_HOME:-}" ]; then
  for sdk in "${ANDROID_HOME:-}" "$HOME/Library/Android/sdk" "$HOME/AppData/Local/Android/Sdk" "$HOME/Android/Sdk"; do
    [ -d "$sdk/ndk/29.0.14206865" ] && ANDROID_NDK_HOME=$sdk/ndk/29.0.14206865 && break
  done
fi
BIN=$(ls -d "$ANDROID_NDK_HOME"/toolchains/llvm/prebuilt/*/bin | head -1)
out="$here/../../openandroiddex-launcher/linuxapp/src/main/jniLibs"
for pair in arm64-v8a:aarch64-linux-android26 armeabi-v7a:armv7a-linux-androideabi26 x86_64:x86_64-linux-android26; do
  abi=${pair%%:*}
  target=${pair#*:}
  mkdir -p "$out/$abi"
  "$BIN/clang" --target="$target" -Os -fPIC -shared -Wall -Wextra -Werror -fvisibility=hidden \
    -Wl,-z,max-page-size=16384 -Wl,-soname,libdexpty.so -Wl,--gc-sections -Wl,--build-id=none \
    -o "$out/$abi/libdexpty.so" "$here/dexpty.c"
  "$BIN/llvm-strip" "$out/$abi/libdexpty.so"
  echo "$abi $(wc -c < "$out/$abi/libdexpty.so" | tr -d ' ') bytes"
done
