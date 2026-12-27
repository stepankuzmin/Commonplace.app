import AppKit

/// Compare the same window before and during interaction, independent of theme and display density.
@MainActor enum CardTests {
    private static var failures = 0

    private static func check(_ passed: Bool, _ message: String) {
        if !passed { failures += 1 }
        print(passed ? "PASS" : "FAIL", message)
    }

    static func run() -> Never {
        app.delegate = nil
        board.saveChanges = {}
        let file = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".canvas")
        do {
            defer { try? FileManager.default.removeItem(at: file) }
            try test(file)
            try testNewCanvas(file)
        } catch {
            check(false, error.localizedDescription)
        }
        exit(failures == 0 ? 0 : 1)
    }

    private static func settle() {
        RunLoop.main.run(until: Date().addingTimeInterval(0.25))
    }

    private static func test(_ file: URL) throws {
        func load(_ width: Int, _ height: Int) throws {
            let node: Record = ["id":"a", "type":"text", "text":"How does **active reading** work?",
                                "x":68, "y":-649, "width":width, "height":height]
            try board.load(JSONSerialization.data(withJSONObject: ["nodes":[node], "edges":[]]))
            settle()
        }

        try load(502, 317)
        click(board.cards[0])
        check(board.cards[0].frame.size == CGSize(width:560,height:600), "Expand a custom card")
        _ = try Board.Snapshot(board).write(to:file, replacing:nil)
        try board.load(Data(contentsOf:file))
        settle()
        click(board.cards[0])
        check(board.cards[0].frame.size == CGSize(width:502,height:317), "Restore original size after reopening")

        for zoom in [0.82, 0.836, 1.0] {
            try load(560, 600) // Older files have no saved compact size.
            let card = board.cards[0]
            board.zoom(by:zoom/board.scale, at:CGPoint(x:512,y:330))
            settle()
            board.hovered = nil
            card.removeControlsIfUnused()
            settle()
            guard card.controls == nil, card.isFormatted else { throw Failure("Expected a rendered preview") }
            let idle = try capture()
            board.hovered = card
            card.use()
            settle()
            let hover = try capture()
            let icons = card.shape.button("ask").union(card.shape.button("expand"))
            let text = card.shape.text
            check(idle.pixels(card,icons) == hover.pixels(card,icons), "Stable icons on hover at \(zoom)x")
            check(idle.pixels(card,text) == hover.pixels(card,text), "Stable text on hover at \(zoom)x")
            // The pressed button may highlight. Its neighbors and the body must stay still.
            let others = card.shape.button("ask").union(card.shape.button("edit"))
            click(card) {
                let held = try capture()
                let button = card.shape.button("expand")
                check(hover.pixels(card,button) != held.pixels(card,button), "Press feedback at \(zoom)x")
                check(idle.pixels(card,others) == held.pixels(card,others), "Stable neighboring icons during press at \(zoom)x")
                check(idle.pixels(card,text) == held.pixels(card,text), "Stable text during press at \(zoom)x")
            }
            check(card.frame.size == CGSize(width:420,height:460), "Restore legacy expanded card at \(zoom)x")
        }
    }

    private static func testNewCanvas(_ file: URL) throws {
        let last = preferences.string(forKey:"lastCanvas")
        let new = file.deletingPathExtension().appendingPathExtension("new.canvas")
        board.saveChanges = { files.changed() }
        defer {
            board.saveChanges = {}
            preferences.set(last,forKey:"lastCanvas")
            try? FileManager.default.removeItem(at:new)
        }
        let node: Record = ["id":"a", "type":"text", "text":"Old", "x":0, "y":0, "width":420, "height":460]
        try JSONSerialization.data(withJSONObject:["nodes":[node], "edges":[]]).write(to:file)
        check(files.open(file) && welcome.isHidden, "Open a canvas with a card")
        board.cards[0].data["text"] = "Edited"
        board.changed()

        check(fileMenu.item(withTitle:"New Canvas…")?.action == #selector(Files.newCanvas), "New Canvas is in the File menu")
        check(files.create(new), "Create a canvas")
        try check(String(contentsOf:file,encoding:.utf8).contains("Edited"), "Save the old canvas before leaving it")
        check(board.cards.isEmpty && !welcome.isHidden, "A new canvas is empty and asks what to explore")
        check(welcome.input.currentEditor() != nil, "The question field is ready for typing")

        board.add(at:.zero)
        check(files.flush() && files.url == new, "Save edits without asking for a name")
        try check(String(contentsOf:new,encoding:.utf8).contains("New idea"), "Save new cards in the new file")
        try check(!String(contentsOf:file,encoding:.utf8).contains("New idea"), "Leave the old file alone")
    }

    private static func mouse(_ type: NSEvent.EventType, at point: CGPoint) -> NSEvent {
        NSEvent.mouseEvent(with:type, location:point, modifierFlags:[], timestamp:ProcessInfo.processInfo.systemUptime,
                           windowNumber:mapWindow.windowNumber, context:nil, eventNumber:1, clickCount:1, pressure:1)!
    }

    private static func click(_ card: Card, whileHeld: (@MainActor () throws -> Void)? = nil) {
        let button = card.shape.button("expand")
        let point = card.convert(CGPoint(x:button.midX,y:button.midY),to:nil)
        if let whileHeld {
            let timer = Timer(timeInterval:0.1,repeats:false) { _ in
                MainActor.assumeIsolated {
                    do { try whileHeld() } catch { check(false,error.localizedDescription) }
                    app.postEvent(mouse(.leftMouseUp,at:point),atStart:true)
                }
            }
            RunLoop.main.add(timer,forMode:.eventTracking)
        } else { app.postEvent(mouse(.leftMouseUp,at:point),atStart:true) }
        mapWindow.contentView?.hitTest(point)?.mouseDown(with:mouse(.leftMouseDown,at:point))
        settle()
    }

    private struct Failure: LocalizedError {
        let errorDescription: String?
        init(_ text: String) { errorDescription = text }
    }

    private static func capture() throws -> NSBitmapImageRep {
        let image = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".png")
        defer { try? FileManager.default.removeItem(at:image) }
        let task = Process()
        task.executableURL = URL(fileURLWithPath:"/usr/sbin/screencapture")
        task.arguments = ["-x","-o","-l",String(mapWindow.windowNumber),image.path]
        try task.run()
        task.waitUntilExit()
        guard task.terminationStatus == 0, let bitmap = NSBitmapImageRep(data:try Data(contentsOf:image)) else {
            throw Failure("Could not capture the test window.")
        }
        return bitmap
    }
}

private extension NSBitmapImageRep {
    @MainActor func pixels(_ card: Card, _ rect: CGRect) -> Data {
        let window = card.convert(rect,to:nil)
        let scale = mapWindow.backingScaleFactor
        let x = Int(window.minX * scale)
        let y = pixelsHigh - Int(window.maxY * scale)
        let w = Int(window.width * scale), h = Int(window.height * scale)
        precondition(x >= 0 && y >= 0 && x+w <= pixelsWide && y+h <= pixelsHigh && w*h > 0)
        var data = Data()
        for row in y..<(y+h) {
            data.append(bitmapData! + row*bytesPerRow + x*bitsPerPixel/8, count:w*bitsPerPixel/8)
        }
        return data
    }
}
