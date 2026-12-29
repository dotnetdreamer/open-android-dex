#!/bin/sh
# make-icons.sh -- the PNGs of the program's icon, out of the drawing next to this file.
# Needs rsvg-convert (Void: librsvg-utils, Debian: librsvg2-bin).
set -e
cd "$(dirname "$0")"
mkdir -p ../src/icons
for size in 48 64 128 256; do
  rsvg-convert -w $size -h $size oadx-messages.svg -o ../src/icons/oadx-messages-$size.png
done
