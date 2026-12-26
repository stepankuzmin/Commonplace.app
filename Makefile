APP = build/MindMap.app
BIN = $(APP)/Contents/MacOS/MindMap

$(BIN): *.swift Info.plist Makefile
	mkdir -p $(APP)/Contents/MacOS
	cp Info.plist $(APP)/Contents/
	swiftc -swift-version 6 -target arm64-apple-macos15.0 -module-cache-path build/modules -O *.swift -o $@
	xattr -d com.apple.FinderInfo $(APP) 2>/dev/null || true
	codesign --force --sign - $(APP)
