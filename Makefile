APP = build/MindMap.app
BIN = $(APP)/Contents/MacOS/MindMap

$(BIN): *.swift Info.plist AppIcon.icns Makefile
	mkdir -p $(APP)/Contents/MacOS $(APP)/Contents/Resources
	cp Info.plist $(APP)/Contents/
	cp AppIcon.icns $(APP)/Contents/Resources/
	swiftc -swift-version 6 -target arm64-apple-macos15.0 -module-cache-path build/modules -O *.swift -o $@
	xattr -d com.apple.FinderInfo $(APP) 2>/dev/null || true
	codesign --force --sign - $(APP)
	[ -n "$$CI" ] || swift scripts/open-canvas-files.swift $(APP)

BENCH_APP = build/bench/MindMap.app
BENCH_BIN = $(BENCH_APP)/Contents/MacOS/MindMap

.PHONY: bench
bench: $(BENCH_BIN) build/bench/run
	build/bench/run $(BENCH_APP) $(TESTS)

# The same code and flags as the app, plus the hooks. Its own bundle ID keeps the user's settings and last canvas untouched.
$(BENCH_BIN): *.swift bench/*.swift Info.plist Makefile
	mkdir -p $(BENCH_APP)/Contents/MacOS
	cp Info.plist $(BENCH_APP)/Contents/
	plutil -replace CFBundleIdentifier -string com.github.stepankuzmin.MindMap.Bench $(BENCH_APP)/Contents/Info.plist
	plutil -remove CFBundleDocumentTypes $(BENCH_APP)/Contents/Info.plist
	plutil -insert NSAppTransportSecurity -json '{"NSAllowsLocalNetworking":true}' $(BENCH_APP)/Contents/Info.plist
	swiftc -swift-version 6 -target arm64-apple-macos15.0 -module-cache-path build/modules -O -D BENCH *.swift bench/*.swift -o $@
	xattr -d com.apple.FinderInfo $(BENCH_APP) 2>/dev/null || true
	codesign --force --sign - $(BENCH_APP)

build/bench/run: bench/run/*.swift Makefile
	mkdir -p build/bench
	swiftc -swift-version 6 -target arm64-apple-macos15.0 -module-cache-path build/modules -O bench/run/*.swift -o $@

.PHONY: test
test: $(BENCH_BIN)
	$(BENCH_BIN) --test-cards
