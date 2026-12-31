#!/bin/sh
# Makes an app from a binary: scripts/bundle.sh BINARY APP IDENTIFIER
set -e
# A new file for the binary. macOS ends a running app whose file is written over.
rm -f "$2/Contents/MacOS/Commonplace"
mkdir -p "$2/Contents/MacOS" "$2/Contents/Resources"
cp Info.plist "$2/Contents/"
plutil -replace CFBundleIdentifier -string "$3" "$2/Contents/Info.plist"
cp assets/Commonplace.icns THIRD-PARTY-NOTICES.md "$2/Contents/Resources/"
# macOS gives these to the app alone, because Info.plist names the folder.
rm -rf "$2/Contents/Resources/fonts"
cp -R assets/fonts "$2/Contents/Resources/"
cp "$1" "$2/Contents/MacOS/Commonplace"
# macOS remembers who may read the key by the Apple team that signed the app. Without a certificate from Apple, also with one
# you made yourself, it remembers only this build and asks again after the next one.
signer=$(security find-identity -v -p codesigning | awk '/"Apple Development: / { print $2; exit }')
# Other programs cannot put code into the app. JavaScriptCore, which reads PDFs, may still make machine code.
codesign --force --options runtime --entitlements scripts/Commonplace.entitlements --sign "${signer:--}" "$2" 2>/dev/null
