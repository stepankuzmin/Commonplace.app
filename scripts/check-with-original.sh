#!/bin/sh
# Passes every test document back and forth between this app and a built checkout of the original:
#   scripts/check-with-original.sh PATH-TO-RABBITHOLE
set -e
cd "$(dirname "$0")/.."
cargo build --quiet --example convert
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
node scripts/check-with-original.mjs "$1" "$(pwd)" "$work"
