#!/bin/sh
# Makes an app from a binary: scripts/bundle.sh BINARY APP IDENTIFIER
set -e
# A new file for the binary. macOS ends a running app whose file is written over.
rm -f "$2/Contents/MacOS/Commonplace"
mkdir -p "$2/Contents/MacOS" "$2/Contents/Resources"
cp Info.plist "$2/Contents/"
plutil -replace CFBundleIdentifier -string "$3" "$2/Contents/Info.plist"
cp assets/Commonplace.icns LICENSE-ORIGINAL THIRD-PARTY-NOTICES.md "$2/Contents/Resources/"
cp "$1" "$2/Contents/MacOS/Commonplace"
# With the same certificate for each build, macOS remembers that the app may read its key. Without one, it asks after each build.
signer="Commonplace Local Signing"
security find-certificate -c "$signer" >/dev/null 2>&1 || signer=-
# Other programs cannot put code into the app. JavaScriptCore, which reads PDFs, may still make machine code.
codesign --force --options runtime --entitlements scripts/Commonplace.entitlements --sign "$signer" "$2" 2>/dev/null
