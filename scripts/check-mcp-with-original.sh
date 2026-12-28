#!/bin/sh
# Has an agent and a person do the same things with this app and with a built checkout of the original, and compares every
# byte the agent gets, except for ids and times:
#   scripts/check-mcp-with-original.sh PATH-TO-RABBITHOLE [SCENE]
set -e
cd "$(dirname "$0")/.."
cargo build --quiet --bin commonplace --example app_without_window
work=$(mktemp -d /tmp/rh-mcp.XXXX)
trap 'rm -rf "$work"' EXIT
node scripts/check-mcp-with-original.mjs "$1" "$(pwd)" "$work" "$2"
