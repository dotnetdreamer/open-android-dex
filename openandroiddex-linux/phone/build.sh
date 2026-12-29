#!/bin/bash
# build.sh -- builds the Messages program, and oadx-stage, the window manager that holds it on the
# screen of a Linux without a desktop, for the two processors a phone's Linux can have, in the image
# of the Dockerfile, and puts them with everything they need in the guest (guest/, the icon) into
# the launcher's assets. From there the phone app copies them into Linux, file by file, as they are.
#
#   ./build.sh           all of it, into the assets, which is where it is committed from
#   ./build.sh here      only this computer's processor, into build/, for test/void-desk.sh
#
# The app has no Linux for a phone with a 32-bit processor. Should it get one: the image can build
# for it, OADX_PHONE_FOR="x86_64-linux-gnu aarch64-linux-gnu arm-linux-gnueabihf" ./build.sh
#
# Run from Git Bash on Windows or any shell on Linux/macOS; needs only Docker. The same sources
# give the same bytes, on every computer and next year.
set -euo pipefail
cd "$(dirname "$0")"
export MSYS_NO_PATHCONV=1      # Git Bash would turn /out into C:/Program Files/Git/out

IMAGE=${OADX_PHONE_IMAGE:-openandroiddex-phone:bookworm}
DEST=../../openandroiddex-launcher/app/src/phonelink/assets/phonelink

ALL=${OADX_PHONE_FOR:-x86_64-linux-gnu aarch64-linux-gnu}
[ "${1:-}" = here ] && ALL=$(uname -m)-linux-gnu
docker build --build-arg "TRIPLETS=$ALL" -t "$IMAGE" .
CID=$(docker create "$IMAGE")
trap 'docker rm -f "$CID" >/dev/null 2>&1 || true' EXIT

mkdir -p build
rm -rf build/bin
docker cp "$CID:/out" build/bin
if [ "${1:-}" = here ]; then
  ls -l build/bin/*/*
  exit
fi

# The folder is only this script's: what was taken out here goes away there.
rm -rf "$DEST/guest" "$DEST/bin"
mkdir -p "$DEST"
cp -r guest "$DEST/guest"
# The menu's picture, with our own files and named by its path. In /usr/local/share/icons it would
# cost every program of this Linux: GTK looks through that folder at each start, where there is one.
cp src/icons/oadx-messages-128.png "$DEST/guest/usr/local/lib/oadx-phone/oadx-messages.png"
cp -r build/bin "$DEST/bin"
find "$DEST" -type f | sort | sed "s|^$DEST/|  |"
