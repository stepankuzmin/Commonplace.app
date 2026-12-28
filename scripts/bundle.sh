#!/bin/sh
# Makes an app from a binary: scripts/bundle.sh BINARY APP IDENTIFIER
set -e
mkdir -p "$2/Contents/MacOS" "$2/Contents/Resources"
cp Info.plist "$2/Contents/"
plutil -replace CFBundleIdentifier -string "$3" "$2/Contents/Info.plist"
cp assets/Rabbithole.icns LICENSE-ORIGINAL THIRD-PARTY-NOTICES.md "$2/Contents/Resources/"
cp "$1" "$2/Contents/MacOS/Rabbithole"
# Other programs cannot put code into the app. JavaScriptCore, which reads PDFs, may still make machine code.
codesign --force --options runtime --entitlements scripts/Rabbithole.entitlements --sign - "$2" 2>/dev/null
