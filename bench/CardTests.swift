import AppKit
import Network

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
            try testFailedAnswer(file)
            try testGroupDrag()
            testPanSpeed()
            try testScrolling()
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

    private static func waitForAnswer(_ card: Card) {
        let deadline = Date().addingTimeInterval(10)
        while card.generation != nil && Date() < deadline { RunLoop.main.run(until: Date().addingTimeInterval(0.02)) }
        settle()
    }

    /// Answers every request with the same event stream.
    private static func serve(_ events: String) throws -> NWListener {
        let listener = try NWListener(using:.tcp, on:.any)
        listener.newConnectionHandler = { connection in
            connection.start(queue:.global())
            connection.receive(minimumIncompleteLength:1, maximumLength:1_000_000) { _,_,_,_ in
                let reply = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n" + events
                connection.send(content:Data(reply.utf8), isComplete:true, completion:.contentProcessed { _ in connection.cancel() })
            }
        }
        listener.start(queue:.global())
        let deadline = Date().addingTimeInterval(5)
        while (listener.port ?? 0) == 0 && Date() < deadline { RunLoop.main.run(until: Date().addingTimeInterval(0.02)) }
        guard let port = listener.port, port != 0 else { throw Failure("The test server did not start.") }
        Router.endpoint = URL(string:"http://127.0.0.1:\(port)/")!
        return listener
    }

    private static func testFailedAnswer(_ file: URL) throws {
        let endpoint = Router.endpoint
        Router.sessionKey = "test"
        defer { Router.endpoint = endpoint; Router.sessionKey = nil }
        func delta(_ text: String) -> String { "data: {\"choices\":[{\"delta\":{\"content\":\"\(text)\"}}]}\n\n" }
        let node: Record = ["id":"a", "type":"text", "text":"Source", "x":0, "y":0, "width":420, "height":460]
        try board.load(JSONSerialization.data(withJSONObject:["nodes":[node], "edges":[]]))
        let child = board.branch(from:board.cards[0], question:"Why?", quote:"Source")

        // The connection drops after the first words.
        let broken = try serve(delta("Half an answer"))
        child.generate(question:"Why?", source:"Source", quote:"Source")
        waitForAnswer(child)
        broken.cancel()
        check(child.raw == "# Why?\n\nHalf an answer", "Keep the error out of the card text")
        check(child.formatted.string.contains("OpenRouter disconnected"), "Show the error on the card")
        check(child.canRetry, "Offer to try again")

        // The offer survives closing the canvas.
        _ = try Board.Snapshot(board).write(to:file, replacing:nil)
        try board.load(Data(contentsOf:file))
        settle()
        let reopened = board.cards[1]
        check(reopened.canRetry && reopened.formatted.string.contains("interrupted"), "Offer to try again after reopening")

        // A retry that also fails keeps the words that arrived before.
        Router.endpoint = URL(string:"http://127.0.0.1:9/")!
        board.reveal(reopened.frame)
        settle()
        board.hovered = nil
        reopened.removeControlsIfUnused()
        settle()
        let idle = try capture()
        board.hovered = reopened
        reopened.use()
        settle()
        let hover = try capture(), header = reopened.shape.button("retry").union(reopened.shape.button("expand"))
        check(idle.pixels(reopened, header) == hover.pixels(reopened, header), "Stable icons on hover with the retry button")
        click(reopened, "retry")
        waitForAnswer(reopened)
        check(!reopened.formatted.string.contains("interrupted"), "The button asks again and shows the new error")
        check(reopened.raw == "# Why?\n\nHalf an answer" && reopened.canRetry, "A failed retry keeps the partial answer")

        let working = try serve(delta("Full answer") + "data: [DONE]\n\n")
        board.navigate(reopened)
        board.retry()
        waitForAnswer(reopened)
        working.cancel()
        check(reopened.raw == "# Why?\n\nFull answer" && !reopened.canRetry, "A successful retry replaces the answer")
        check(reopened.data["mindMapUnfinished"] == nil, "A finished answer leaves no mark in the file")
        check(board.cards.count == 2, "A retry adds no card")

        reopened.data["mindMapUnfinished"] = true
        reopened.toggle()
        check(!reopened.canRetry, "No retry while the text is being edited")
        reopened.controls!.editor.insertText("My words", replacementRange:NSRange(location:0,length:0))
        reopened.toggle()
        check(!reopened.canRetry, "Editing the text keeps it from being replaced")
    }

    private static func testGroupDrag() throws {
        func node(_ id: String, _ type: String, _ x: Int, _ y: Int, _ width: Int, _ height: Int) -> Record {
            ["id":id, "type":type, fields[type]!:id, "x":x, "y":y, "width":width, "height":height]
        }
        let nodes = [node("outer","group",0,0,900,700), node("inner","group",20,100,400,500), node("in inner","text",40,200,300,300),
                     node("inside","text",500,200,300,300), node("half inside","text",800,300,300,300), node("outside","text",1200,0,300,300)]
        let link: Record = ["id":"link", "fromNode":"in inner", "toNode":"inside"]
        try board.load(JSONSerialization.data(withJSONObject:["nodes":nodes, "edges":[link]]))
        settle()
        let start = board.cards.map(\.frame.origin)
        func drag(_ card: Card, _ x: Int, _ y: Int) {
            let point = card.convert(CGPoint(x:card.bounds.midX,y:card.bounds.maxY-20),to:nil)
            let view = mapWindow.contentView!.hitTest(point)!
            view.mouseDown(with:mouse(.leftMouseDown,at:point))
            let event = CGEvent(mouseEventSource:nil,mouseType:.leftMouseDragged,mouseCursorPosition:.zero,mouseButton:.left)!
            event.setIntegerValueField(.mouseEventDeltaX,value:Int64(x))
            event.setIntegerValueField(.mouseEventDeltaY,value:Int64(y))
            view.mouseDragged(with:NSEvent(cgEvent:event)!)
            settle()
        }
        func moved() -> [String] {
            zip(board.cards,start).filter { $0.frame.origin != $1 }.map { $0.0.id }
        }

        drag(board.cards[0],60,30)
        check(moved() == ["outer","inner","in inner","inside"], "A group carries the cards that are fully inside it")
        let steps = zip(board.cards,start).prefix(4).map { CGSize(width:$0.frame.minX-$1.x,height:$0.frame.minY-$1.y) }
        check(steps.allSatisfy { abs($0.width-steps[0].width) < 0.01 && abs($0.height-steps[0].height) < 0.01 }, "Carried cards keep their places in the group")
        check(board.cards.allSatisfy { $0.data["x"] as? Int == Int($0.frame.minX.rounded()) && $0.data["y"] as? Int == Int(-$0.frame.maxY.rounded()) },
              "Save the new places of carried cards")

        // Dropping the group over another card does not pick that card up.
        let outside = board.cards[5], place = outside.frame.origin
        drag(board.cards[0],Int((outside.frame.minX-100-board.cards[0].frame.minX)*board.scale),0)
        check(outside.frame.origin == place, "Cards on the way stay where they are")

        board.fit()
        settle()
        let inside = board.cards[3], group = board.cards[0].frame
        drag(inside,20,0)
        check(board.cards[0].frame == group, "Dragging a card leaves its group alone")
    }

    private static func testPanSpeed() {
        let saved = preferences.object(forKey:"trackpadPanSpeed")
        defer { preferences.set(saved,forKey:"trackpadPanSpeed") }
        preferences.set(100,forKey:"trackpadPanSpeed")
        settings.show()
        settle()
        let window = app.windows.first { $0.title == "Settings" }!
        // SwiftUI draws the slider itself, so find its row from the switch in the row below.
        func toggles(_ view: NSView) -> [NSView] { view is NSSwitch ? [view] : view.subviews.flatMap(toggles) }
        let toggle = toggles(window.contentView!)[0]
        let below = toggle.convert(toggle.bounds,to:nil)
        func drag(to x: CGFloat) -> Int {
            for (type,x) in [(NSEvent.EventType.leftMouseDown,below.maxX-30),(.leftMouseDragged,x),(.leftMouseUp,x)] {
                window.sendEvent(mouse(type,at:CGPoint(x:x,y:below.midY+39),in:window))
                settle()
            }
            return preferences.integer(forKey:"trackpadPanSpeed")
        }
        check(drag(to:below.maxX+200) == 300, "Drag the pan speed slider to 300%")
        check(drag(to:below.minX-600) == 50, "Drag the pan speed slider to 50%")
        let middle = drag(to:below.maxX-125)
        check(middle > 100 && middle < 250 && middle % 10 == 0, "The pan speed slider moves in steps of 10%")
        window.close()
    }

    private static func testScrolling() throws {
        let long = (1...120).map { "Paragraph \($0) with some words." }.joined(separator:"\n\n")
        func node(_ id: String, _ x: Int, _ text: String) -> Record {
            ["id":id, "type":"text", "text":text, "x":x, "y":0, "width":420, "height":460]
        }
        /// Two-finger events at points in the window, delivered to the view there, then the event for lifting the fingers.
        func swipe(_ points: [CGPoint], _ x: Int, _ y: Int, drift: Int = 1, momentum: Bool = false) {
            func send(_ point: CGPoint, _ x: Int, _ y: Int, _ phase: Int64) {
                let event = CGEvent(scrollWheelEvent2Source:nil,units:.pixel,wheelCount:2,wheel1:Int32(y),wheel2:Int32(x),wheel3:0)!
                event.location = CGPoint(x:point.x,y:NSScreen.screens[0].frame.height-point.y)
                event.setIntegerValueField(.scrollWheelEventIsContinuous,value:1)
                event.setIntegerValueField(momentum ? .scrollWheelEventMomentumPhase : .scrollWheelEventScrollPhase,value:phase)
                mapWindow.contentView!.hitTest(point)!.scrollWheel(with:NSEvent(cgEvent:event)!)
                // A trackpad sends an event every 8 ms. AppKit moves the text between them.
                RunLoop.main.run(until: Date().addingTimeInterval(0.008))
            }
            for (i,point) in points.enumerated() { send(point,i == 0 ? x+drift : x,y,i == 0 ? 1 : 2) }
            send(points.last!,0,0,momentum ? 3 : 4)
            settle()
        }
        func offset(_ card: Card) -> CGFloat { card.use().scroll.contentView.bounds.minY }
        func setUp() throws -> (selected: Card, other: Card, short: Card) {
            try board.load(JSONSerialization.data(withJSONObject:["nodes":[node("selected",0,long),node("other",500,long),node("short",1000,"Short")], "edges":[]]))
            settle()
            let cards = board.cards
            board.focus(cards[0],revealCard:false)
            return (cards[0],cards[1],cards[2])
        }
        func middle(_ card: Card) -> CGPoint { card.convert(CGPoint(x:card.bounds.midX,y:card.bounds.midY),to:nil) }
        let above = CGPoint(x:500,y:560)

        // Unless drift is 0, a swipe moves one pixel sideways at the start, as fingers do.
        var cards = try setUp(), start = board.bounds.origin
        swipe(Array(repeating:middle(cards.selected),count:10),0,-10)
        check(offset(cards.selected) > 80 && board.bounds.origin == start, "Scroll the selected card even when the fingers drift")
        // AppKit ignores simulated momentum in a live scroll view, so only the canvas can be checked here.
        swipe(Array(repeating:middle(cards.selected),count:5),0,-10,momentum:true)
        check(board.bounds.origin == start, "Momentum over the card leaves the canvas still")
        let before = offset(cards.selected)
        board.hovered = nil
        cards.selected.removeControlsIfUnused()
        settle()
        check(cards.selected.controls == nil, "The card is a picture once the pointer leaves it")
        swipe(Array(repeating:above,count:5),0,-10,momentum:true)
        check(offset(cards.selected) > before && board.bounds.origin == start, "Momentum stays with the card after the pointer leaves it")

        cards = try setUp()
        start = board.bounds.origin
        swipe(Array(repeating:middle(cards.selected),count:10),-10,-10)
        check(offset(cards.selected) > 80 && board.bounds.origin == start, "A diagonal swipe scrolls the selected card")

        cards = try setUp()
        start = board.bounds.origin
        swipe(Array(repeating:middle(cards.other),count:10),0,-10,drift:0)
        check(offset(cards.other) == 0 && board.bounds.origin.y != start.y, "A swipe over a card that is not selected moves the canvas")

        cards = try setUp()
        start = board.bounds.origin
        swipe([above] + Array(repeating:middle(cards.selected),count:9),0,-10)
        check(offset(cards.selected) == 0 && board.bounds.origin.y != start.y, "A swipe that starts on the canvas keeps moving the canvas")

        cards = try setUp()
        board.focus(cards.short,revealCard:false)
        start = board.bounds.origin
        swipe(Array(repeating:middle(cards.short),count:10),0,-10,drift:0)
        check(board.bounds.origin.y != start.y, "A swipe over a selected card without more text moves the canvas")
    }

    private static func mouse(_ type: NSEvent.EventType, at point: CGPoint, in window: NSWindow = mapWindow) -> NSEvent {
        NSEvent.mouseEvent(with:type, location:point, modifierFlags:[], timestamp:ProcessInfo.processInfo.systemUptime,
                           windowNumber:window.windowNumber, context:nil, eventNumber:1, clickCount:1, pressure:1)!
    }

    private static func click(_ card: Card, _ name: String = "expand", whileHeld: (@MainActor () throws -> Void)? = nil) {
        let button = card.shape.button(name)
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
