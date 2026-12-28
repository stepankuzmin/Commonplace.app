APP = build/MindMapGPUI.app

.PHONY: app test
app:
	cargo build --release
	mkdir -p $(APP)/Contents/MacOS $(APP)/Contents/Resources
	cp Info.plist $(APP)/Contents/
	cp AppIcon.icns $(APP)/Contents/Resources/
	cp target/release/MindMapGPUI $(APP)/Contents/MacOS/
	codesign --force --sign - $(APP)

test:
	cargo test
