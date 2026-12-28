#!/bin/sh
# Makes assets/Commonplace.icns from assets/icon.svg, the favicon of the original in the shape of a Mac icon.
set -e
folder=$(mktemp -d)/Commonplace.iconset
mkdir "$folder"
for size in 16 32 128 256 512; do
  sips -s format png -z $size $size assets/icon.svg --out "$folder/icon_${size}x$size.png" >/dev/null
  sips -s format png -z $((size * 2)) $((size * 2)) assets/icon.svg --out "$folder/icon_${size}x$size@2x.png" >/dev/null
done
iconutil --convert icns "$folder" --output assets/Commonplace.icns
rm -r "$folder"
