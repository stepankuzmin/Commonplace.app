#!/bin/sh
# Sends events to the real app from a script, with settings and files in a folder of its own.
#   scripts/drive.sh SCRIPT [FILE.canvas]
# Each line of SCRIPT is one command. Positions are in points from the top left corner of the window.
#   click X Y [COUNT]   right-click X Y   drag X1 Y1 X2 Y2   key cmd-z   type TEXT
#   scroll X Y DX DY COUNT   wheel X Y DX DY COUNT   pinch X Y DELTA
#   wait MS   shot FILE.png   state   cost pan|zoom|read COUNT   quit
# The rest of the commands are in src/drive.rs. The window stays hidden unless MINDMAP_DRIVE_SHOW is set.
set -e
script=$(realpath "$1")
[ -z "$2" ] || canvas=$(realpath "$2")
cd "$(dirname "$0")/.."
CARGO_TARGET_DIR=target/drive cargo build --release --features drive
mkdir -p build/drive-home
HOME="$PWD/build/drive-home" MINDMAP_DRIVE="$script" exec target/drive/release/MindMapGPUI ${canvas:+"$canvas"}
