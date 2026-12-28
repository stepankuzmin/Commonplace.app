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
            defer {
                try? FileManager.default.removeItem(at: file)
                history.finish()
                try? FileManager.default.removeItem(at: History.folder)
            }
            try test(file)
            try testNewCanvas(file)
            try testFailedAnswer(file)
            try testGroupDrag()
            try testDelete(file)
            try testHistory(file)
            testPanSpeed()
            try testScrolling()
            try testStillText()
        } catch {
            check(false, error.localizedDescription)
        }
        exit(failures == 0 ? 0 : 1)
    }

    private static func settle() {
        RunLoop.main.run(until: Date().addingTimeInterval(0.25))
    }

    @MainActor private final class MenuProbe: NSObject {
        var opened = false
        @objc func tracking(_ notification:Notification) {
            guard let menu = notification.object as? NSMenu, menu.title == "Card menu" else { return }
            opened = true
            menu.perform(#selector(NSMenu.cancelTracking),with:nil,afterDelay:0.1,inModes:[.eventTracking,.default])
        }
    }

    private static func test(_ file: URL) throws {
        func load(_ width: Int, _ height: Int) throws {
            let node: Record = ["id":"a", "type":"text", "text":"How does **active reading** work?",
                                "x":68, "y":-649, "width":width, "height":height]
            try board.load(JSONSerialization.data(withJSONObject: ["nodes":[node], "edges":[]]))
            settle()
        }

        func pull(_ point:CGPoint, dx:CGFloat, dy:CGFloat) {
            let end = CGPoint(x:point.x+dx,y:point.y+dy)
            let view = mapWindow.contentView?.hitTest(point)
            view?.mouseDown(with:mouse(.leftMouseDown,at:point))
            view?.mouseDragged(with:mouse(.leftMouseDragged,at:end))
            view?.mouseUp(with:mouse(.leftMouseUp,at:end))
            settle()
        }
        let appearance = app.appearance
        for mode in [NSAppearance.Name.darkAqua,.aqua] {
            app.appearance = NSAppearance(named:mode)
            settle()
            mapWindow.effectiveAppearance.performAsCurrentDrawingAppearance {
                check(toolbar.layer?.backgroundColor == barColor.cgColor &&
                      tools.layer?.backgroundColor == barColor.cgColor &&
                      composer.layer?.backgroundColor == paper.cgColor &&
                      mapWindow.contentView?.layer?.backgroundColor == canvasColor.cgColor,
                      "Canvas, input and toolbars follow a live switch to " + mode.rawValue)
            }
        }
        app.appearance = appearance
        try load(420, 290)
        board.zoom(by:0.82/board.scale,at:CGPoint(x:512,y:330))
        settle()
        let node = board.cards[0], start = node.frame
        pull(node.convert(CGPoint(x:412,y:8),to:nil),dx:82,dy:-41)
        check(node.frame == CGRect(x:start.minX,y:start.minY-50,width:520,height:340), "Resize from the corner at 82% without moving the header")
        _ = try Board.Snapshot(board).write(to:file, replacing:nil)
        try board.load(Data(contentsOf:file))
        settle()
        let reopened = board.cards[0]
        check(reopened.frame.size == CGSize(width:520,height:340), "Keep resized dimensions after reopening")
        let title = reopened.convert(CGPoint(x:90,y:reopened.bounds.height-18),to:nil)
        let buttons = reopened.use().subviews.compactMap { $0 as? CardButton }.filter { !$0.isHidden }.sorted { $0.frame.minX < $1.frame.minX }
        check(buttons.count == 3 && buttons.first?.toolTip?.hasPrefix("Collapse") == true && buttons.last?.toolTip == "Card menu", "Header shows only collapse, open and menu")
        check(tools.subviews.compactMap { ($0 as? NSButton)?.toolTip } == ["Share and export","Toggle theme","Settings"], "Only share, theme and settings on the right")
        let observer = MenuProbe()
        NotificationCenter.default.addObserver(observer,selector:#selector(MenuProbe.tracking(_:)),name:NSMenu.didBeginTrackingNotification,object:nil)
        board.focus(nil)
        click(reopened,"more")
        NotificationCenter.default.removeObserver(observer)
        check(observer.opened && board.focused === reopened, "Open the menu on the clicked card")
        mapWindow.contentView?.hitTest(title)?.mouseDown(with:mouse(.leftMouseDown,at:title,count:2))
        settle()
        check(library.reading && board.focused === reopened, "Double-click the title to open chat")
        library.leave()

        try load(502, 317)
        let parent = board.cards[0], original = parent.frame
        func chooseItem(_ title:String, on card:Card) throws {
            let menu = card.cardMenu()
            let index = menu.indexOfItem(withTitle:title)
            guard index >= 0 else { throw Failure("Missing card action " + title) }
            menu.performActionForItem(at:index)
        }
        try chooseItem("Edit Markdown",on:parent)
        check(parent.editing, "Menu edits Markdown")
        try chooseItem("Done editing",on:parent)
        try chooseItem("Ask…",on:parent)
        check(!parent.editing && composer.owner === parent, "Menu asks about the card")
        composer.cancel()
        let child = board.branch(from:parent,question:"Why?",quote:"active reading")
        board.navigate(parent)
        settle()
        let viewport = board.bounds
        click(parent)
        check(library.reading && board.focused === parent && parent.frame == original, "Expand opens the clicked document without resizing")
        if library.reading {
            func pressReaderButton(_ point:CGPoint) {
                let target = mapWindow.contentView?.hitTest(point)
                (target as? NSButton)?.performClick(nil)
                settle()
            }
            let side = board.frame
            check(composer.owner === parent && !composer.isHidden && composer.frame.minY < 20, "Chat opens with bottom input")
            pressReaderButton(CGPoint(x:side.maxX-100,y:side.maxY-143))
            check(board.focused === child && library.reading, "Open a branch from the right sidebar")
            let divider = CGPoint(x:side.maxX-260,y:side.midY)
            let handle = mapWindow.contentView?.hitTest(divider)
            pull(divider,dx:-70,dy:0)
            check(handle === mapWindow.contentView?.hitTest(CGPoint(x:divider.x-70,y:divider.y)) && composer.frame.maxX < divider.x-70, "Drag the sidebar divider and keep the input in the document column")
            check(composer.owner === child && !composer.isHidden, "Ask a follow-up on the open branch")
            let endpoint = Router.endpoint
            let server = try serve("data: {\"choices\":[{\"delta\":{\"content\":\"Answer\"}}]}\n\ndata: [DONE]\n\n")
            Router.sessionKey = "test"
            defer { server.cancel(); Router.endpoint = endpoint; Router.sessionKey = nil }
            mapWindow.makeFirstResponder(composer.input)
            composer.input.insertText("Follow-up?",replacementRange:NSRange(location:0,length:0))
            composer.send.performClick(nil)
            if let answer = board.focused {
                waitForAnswer(answer)
                check(composer.input.undoManager?.canUndo == false, "Undo cannot reach a question sent on another branch")
                check(answer.raw.hasSuffix("Answer") && board.links.last?.0 === child && composer.owner === answer && !composer.isHidden, "Send a follow-up and keep the input on its answer")
            }
            pressReaderButton(CGPoint(x:side.maxX-197,y:side.maxY-32))
            check(!library.reading && board.bounds == viewport, "Return to the same canvas viewport")
        }
        let fold = parent.shape.button("collapse")
        click(at:parent.convert(CGPoint(x:fold.midX,y:fold.midY),to:nil))
        check(parent.frame.height == 38 && parent.frame.maxY == original.maxY && child.frame.height == 440, "Collapse only the clicked card to its header")
        _ = try Board.Snapshot(board).write(to:file, replacing:nil)
        try board.load(Data(contentsOf:file))
        settle()
        let restored = board.cards[0]
        check(restored.frame.height == 38, "Reopen collapsed")
        if restored.frame.height == 38 {
            click(restored)
            check(library.reading && restored.frame.height == 38, "Open a collapsed card without unfolding it")
            library.leave()
            click(restored,"collapse")
            check(restored.frame == original, "Unfold to original dimensions")
            for height in [38,317] {
                let button = restored.shape.button("collapse")
                let point = restored.convert(CGPoint(x:button.midX,y:button.midY),to:nil)
                mapWindow.contentView?.hitTest(point)?.rightMouseDown(with:mouse(.rightMouseDown,at:point))
                settle()
                check(restored.frame.height == CGFloat(height) && board.cards[1].frame.height == (height == 38 ? 38 : 440), "Right-click toggles branch to height \(height)")
            }
        }

        let extra = board.add(at:.zero)
        try chooseItem("Connect to…",on:restored)
        try chooseItem("Connect here",on:extra)
        check(board.links.last?.0 === restored && board.links.last?.1 === extra, "Connect two cards from their menus")

        for zoom in [0.82, 0.836, 1.0] {
            try load(560, 600)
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
            let icons = card.shape.button("collapse").union(card.shape.button("more"))
            let text = card.shape.text
            check(idle.pixels(card,icons) == hover.pixels(card,icons), "Stable icons on hover at \(zoom)x")
            check(idle.pixels(card,text) == hover.pixels(card,text), "Stable text on hover at \(zoom)x")
            // The pressed button may highlight. Its neighbors and the body must stay still.
            let others = ["collapse","more"].map { card.shape.button($0) }
            click(card) {
                let held = try capture()
                let button = card.shape.button("expand")
                check(hover.pixels(card,button) != held.pixels(card,button), "Press feedback at \(zoom)x")
                check(others.allSatisfy { idle.pixels(card,$0) == held.pixels(card,$0) }, "Stable neighboring icons during press at \(zoom)x")
                check(idle.pixels(card,text) == held.pixels(card,text), "Stable text during press at \(zoom)x")
            }
            check(library.reading && card.frame.size == CGSize(width:560,height:600), "Open legacy card unchanged at \(zoom)x")
            library.leave()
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
    private static func serve(_ events: String, finish: Bool = true) throws -> NWListener {
        let listener = try NWListener(using:.tcp, on:.any)
        listener.newConnectionHandler = { connection in
            connection.start(queue:.global())
            connection.receive(minimumIncompleteLength:1, maximumLength:1_000_000) { _,_,_,_ in
                let reply = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n" + events
                connection.send(content:Data(reply.utf8), isComplete:finish, completion:.contentProcessed { _ in if finish { connection.cancel() } })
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
        let hover = try capture(), header = reopened.shape.button("collapse").union(reopened.shape.button("more"))
        check(idle.pixels(reopened, header) == hover.pixels(reopened, header), "Stable icons on hover when retry is available")
        let actions = reopened.cardMenu()
        guard let retry = actions.items.firstIndex(where:{ $0.action == #selector(Card.retry) }) else { throw Failure("Missing retry menu action") }
        actions.performActionForItem(at:retry)
        waitForAnswer(reopened)
        check(!reopened.formatted.string.contains("interrupted"), "The menu asks again and shows the new error")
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

    private static func testDelete(_ file: URL) throws {
        func node(_ id: String, _ x: Int) -> Record {
            ["id":id, "type":"text", "text":"Source words in \(id)", "x":x, "y":0, "width":420, "height":460]
        }
        let edges: [Record] = [["id":"ab", "fromNode":"a", "toNode":"b", "label":"Why?", "mindMapSelection":"Source"],
                               ["id":"bc", "fromNode":"b", "toNode":"c", "color":"4"]]
        func setUp() throws {
            try board.load(JSONSerialization.data(withJSONObject:["nodes":[node("a",0),node("b",600),node("c",1200)], "edges":edges]))
            settle()
        }
        func press(at point: CGPoint) {
            mapWindow.contentView!.hitTest(point)!.mouseDown(with:mouse(.leftMouseDown,at:point))
            settle()
        }
        func pressLink(_ x: CGFloat, _ y: CGFloat) { press(at:board.convert(CGPoint(x:x,y:y),to:nil)) }
        func pressHeader(_ card: Card) { press(at:card.convert(CGPoint(x:card.bounds.midX,y:card.bounds.maxY-20),to:nil)) }
        func pressDelete() {
            mapWindow.firstResponder!.keyDown(with:NSEvent.keyEvent(with:.keyDown, location:.zero, modifierFlags:[], timestamp:0,
                windowNumber:mapWindow.windowNumber, context:nil, characters:"\u{7F}", charactersIgnoringModifiers:"\u{7F}", isARepeat:false, keyCode:51)!)
            settle()
        }
        func undo() { mapWindow.firstResponder!.tryToPerform(Selector(("undo:")),with:nil); settle() }
        func redo() { mapWindow.firstResponder!.tryToPerform(Selector(("redo:")),with:nil); settle() }
        func cards() -> [String] { board.cards.map(\.id) }
        func links() -> [String] { board.links.map { $0.0.id + $0.1.id } }
        func isWhole() -> Bool {
            cards() == ["a","b","c"] && links() == ["ab","bc"] && board.edges as NSArray == edges as NSArray && board.cards[0].passages == ["Source"]
        }

        try setUp()
        let line = CGRect(x:490,y:210,width:40,height:40) // Between cards b and c, measured from b.
        let idle = try capture()
        pressLink(1110,-230)
        let selected = try capture()
        check(idle.pixels(board.cards[1],line) != selected.pixels(board.cards[1],line), "A clicked link looks selected")
        pressDelete()
        check(cards() == ["a","b","c"] && links() == ["ab"] && board.edges.count == 1, "Delete removes only the selected link")
        undo()
        check(isWhole(), "Undo restores the link and its fields")

        pressLink(510,(board.cards[0].height(of:"Source")!-230)/2)
        pressDelete()
        check(links() == ["bc"] && board.cards[0].passages.isEmpty, "Deleting a link clears the passage it came from")
        undo()
        check(isWhole(), "Undo restores the passage")

        pressLink(1110,-100)
        pressDelete()
        check(isWhole(), "Delete does nothing without a selection")

        pressHeader(board.cards[1])
        pressDelete()
        check(cards() == ["a","c"] && links().isEmpty && board.edges.isEmpty, "Delete removes the selected card and its links")
        _ = try Board.Snapshot(board).write(to:file, replacing:nil)
        undo()
        check(isWhole() && board.focused === board.cards[1] && board.cards[1].superview != nil, "Undo restores the card, its place and its links")
        redo()
        check(cards() == ["a","c"] && links().isEmpty, "Redo deletes the card again")
        try board.load(Data(contentsOf:file))
        settle()
        check(cards() == ["a","c"] && links().isEmpty, "The deletion is saved")
        undo()
        check(cards() == ["a","c"], "Undo does not bring cards into another canvas")

        // A link made after the undo belongs to the card too.
        try setUp()
        pressHeader(board.cards[1])
        pressDelete()
        undo()
        _ = board.branch(from:board.cards[1],question:"More?",quote:"")
        redo()
        let ids = Set(cards())
        check(board.edges.allSatisfy { ids.contains($0["fromNode"] as! String) && ids.contains($0["toNode"] as! String) }, "No link is left pointing at a card that redo deleted")

        try setUp()
        board.focus(board.cards[1])
        mapWindow.makeFirstResponder(board.cards[1].use().editor)
        pressDelete()
        check(cards() == ["a","c"], "Delete works after a click on the card's text")

        try setUp()
        let card = board.cards[1]
        card.toggle()
        card.controls!.editor.setSelectedRange(NSRange(location:6,length:0))
        pressDelete()
        check(cards() == ["a","b","c"] && card.raw == "Sourc words in b", "Delete while editing removes text, not the card")

        try setUp()
        let answer = Task<Void,Never> { try? await Task.sleep(for:.seconds(60)) }
        board.cards[1].generation = answer
        pressHeader(board.cards[1])
        pressDelete()
        check(cards() == ["a","c"] && answer.isCancelled, "Deleting a card stops its answer")
        for _ in 0..<2 {
            board.navigate(board.cards[0])
            pressDelete()
        }
        check(board.cards.isEmpty && !welcome.isHidden, "An empty canvas asks what to explore")
        undo()
        check(cards() == ["c"] && welcome.isHidden, "Undo brings back the last card")

        composer.show(board.cards[0],focus:true)
        composer.input.insertText("Why?",replacementRange:NSRange(location:0,length:0))
        settle()
        for _ in 0..<2 { undo() }
        check(composer.input.string.isEmpty && cards() == ["c"], "Undo in the question box changes only its text")
        composer.cancel()
        undo()
        check(cards() == ["a","c"], "Undo on the canvas still restores cards after typing a question")
    }

    /// Sends Undo or Redo the way the Edit menu does.
    private static func send(_ action: String) {
        mapWindow.firstResponder!.tryToPerform(Selector((action)),with:nil)
        settle()
    }

    private static func testHistory(_ file: URL) throws {
        let endpoint = Router.endpoint, last = preferences.string(forKey:"lastCanvas")
        let other = file.deletingPathExtension().appendingPathExtension("other.canvas")
        let copy = file.deletingPathExtension().appendingPathExtension("copy.canvas")
        Router.sessionKey = "test"
        board.saveChanges = { files.changed() }
        defer {
            Router.endpoint = endpoint
            Router.sessionKey = nil
            board.saveChanges = {}
            preferences.set(last,forKey:"lastCanvas")
            for file in [other,copy] { try? FileManager.default.removeItem(at:file) }
        }
        func delta(_ text: String) -> String { "data: {\"choices\":[{\"delta\":{\"content\":\"\(text)\"}}]}\n\n" }
        func state() -> NSDictionary { ["nodes":board.cards.map(\.data),"edges":board.edges] }
        func type(_ text: String, in card: Card) {
            let editor = card.use().editor
            mapWindow.makeFirstResponder(editor)
            for letter in text { editor.insertText(String(letter),replacementRange:editor.selectedRange()) }
        }
        func drag(_ card: Card) {
            let point = card.convert(CGPoint(x:card.bounds.midX,y:card.bounds.maxY-20),to:nil)
            let view = mapWindow.contentView!.hitTest(point)!
            view.mouseDown(with:mouse(.leftMouseDown,at:point))
            for _ in 0..<5 {
                let event = CGEvent(mouseEventSource:nil,mouseType:.leftMouseDragged,mouseCursorPosition:.zero,mouseButton:.left)!
                event.setIntegerValueField(.mouseEventDeltaX,value:8)
                view.mouseDragged(with:NSEvent(cgEvent:event)!)
            }
            view.mouseUp(with:mouse(.leftMouseUp,at:point))
        }
        func ask(_ card: Card, _ question: String) {
            card.ask()
            composer.input.string = question
            card.submit()
        }

        check(files.create(file), "Create a canvas for the history")
        var states = [state()]
        /// Runs one action and checks that Undo takes it back in one step and Redo repeats it.
        func step(_ name: String, _ action: () throws -> Void) rethrows {
            try action()
            settle()
            let before = states.last!, after = state()
            check(before != after, "\(name) changes the canvas")
            send("undo:")
            check(state() == before, "Undo: \(name)")
            send("redo:")
            check(state() == after, "Redo: \(name)")
            states.append(after)
        }
        step("New card") { board.add(at:.zero) }
        step("Edit text") {
            board.focus(board.cards[0])
            board.editFocused()
            board.cards[0].controls!.editor.selectAll(nil)
            type("A source card",in:board.cards[0])
            board.cards[0].toggle()
        }
        let server = try serve(delta("Full answer") + "data: [DONE]\n\n")
        step("Ask") {
            ask(board.cards[0],"Why?")
            waitForAnswer(board.cards[1])
        }
        check(board.cards[1].raw == "# Why?\n\nFull answer", "Redo brings back the whole answer")
        step("Note") {
            board.cards[0].selection = NSRange(location:2,length:6)
            board.cards[0].ask()
            composer.input.string = "My note"
            composer.preset(composer.presets[3])
        }
        check(board.cards[0].passages == ["source"], "Redo marks the passage again")
        step("New link card") { board.add(at:CGPoint(x:-600,y:0),type:"link") }
        step("Edit link card") {
            type("example.com",in:board.cards[3])
            board.navigate(board.cards[3])
        }
        step("Connect") { board.choose(board.cards[3]); board.choose(board.cards[1]) }
        step("Collapse") { board.cards[1].toggleCollapse() }
        step("Rate") {
            composer.show(board.cards[1],focus:false)
            composer.rate(composer.votes[0])
            composer.cancel()
        }
        step("Card text size") {
            let item = NSMenuItem()
            item.tag = 10
            board.focus(board.cards[1])
            board.resizeReading(item)
        }
        step("Import") { transfer.receive("# Imported\n\nText") }
        step("New group") { board.add(at:.zero,type:"group") }
        step("Drag a group with its cards") {
            board.cards[1].frame.origin = CGPoint(x:board.cards[0].frame.minX+20,y:board.cards[0].frame.minY+20)
            board.cards[1].frame.size = CGSize(width:200,height:120)
            board.fit()
            settle()
            drag(board.cards[0])
        }
        step("Delete") { board.navigate(board.cards[2]); board.delete(nil) }
        server.cancel()

        // Quit in the middle and come back.
        let middle = states.count/2
        for _ in middle..<states.count-1 { send("undo:") }
        check(state() == states[middle], "Undo half of the changes")
        check(files.flush(), "Save with undone changes")
        try JSONSerialization.data(withJSONObject:["nodes":[Record](),"edges":[Record]()]).write(to:other)
        check(files.open(other) && !history.canUndo && !history.canRedo, "Another canvas has its own history")
        check(files.open(file), "Reopen the canvas")
        var same = true
        for old in states[..<middle].reversed() { send("undo:"); same = same && state() == old }
        check(same && !history.canUndo, "Undo changes from before the canvas was closed, back to the start")
        for new in states[1...] { send("redo:"); same = same && state() == new }
        check(same && !history.canRedo, "Redo everything, up to the last change")

        // A new change drops the undone ones.
        send("undo:")
        board.add(at:.zero)
        settle()
        check(!history.canRedo, "A new change drops the undone changes")
        check(files.flush(), "Save the new change")

        // The terminal command or another app changes the file.
        let mine = state()
        check(files.open(other), "Leave the canvas")
        var document = try JSONSerialization.jsonObject(with:Data(contentsOf:file)) as! Record
        var nodes = document["nodes"] as! [Record]
        nodes.append(["id":"outside","type":"text","text":"Outside","x":5000,"y":0,"width":420,"height":460])
        document["nodes"] = Array(nodes.reversed())
        try JSONSerialization.data(withJSONObject:document).write(to:file)
        check(files.open(file) && board.cards[0].id == "outside", "Open a canvas that another app changed")
        send("undo:")
        check(state() == mine, "Undo takes back what the other app changed")

        try files.write(copy)
        send("undo:")
        let earlier = state()
        check(earlier != mine && files.flush() && files.open(file) && files.open(copy), "Save As keeps the history")
        send("redo:")
        check(state() == mine, "The copy has a history of its own")
        check(files.create(copy) && !history.canUndo, "A new canvas that replaces a file starts without its history")

        // Typing comes first, then the canvas.
        board.add(at:.zero)
        settle()
        type("abc",in:board.cards[0])
        settle()
        send("undo:")
        check(board.cards.count == 1 && board.cards[0].raw == "New idea", "Undo while typing takes back the typing")
        send("undo:")
        check(board.cards.isEmpty && !welcome.isHidden, "Undo again takes back the new card")

        // Undo while an answer arrives.
        board.add(at:.zero)
        board.cards[0].toggle()
        board.cards[0].data["text"] = "Source"
        settle()
        let slow = try serve(delta("Half"),finish:false)
        ask(board.cards[0],"Slow?")
        settle()
        let child = board.cards[1]
        check(child.generation != nil && child.raw.hasSuffix("Half"), "An answer is arriving")
        send("undo:")
        check(board.cards.count == 1 && child.generation == nil, "Undo stops the answer and takes back the question")
        send("redo:")
        check(board.cards.count == 2 && board.cards[1].canRetry && board.cards[1].raw.hasSuffix("Half"), "Redo brings back the unfinished answer")
        slow.cancel()

        // Recording must not delay the frame after a drop.
        let many: [Record] = (0..<525).map { ["id":"\($0)","type":"text","text":String(repeating:"Some words. ",count:200),"x":$0%25*500,"y":$0/25*500,"width":420,"height":460] }
        try board.load(JSONSerialization.data(withJSONObject:["nodes":many,"edges":[]]))
        settle()
        for card in board.cards.prefix(100) { card.data["x"] = 7 }
        let clock = ContinuousClock()
        let moved = clock.measure { history.record() }, still = clock.measure { history.record() }
        print("Recording 525 cards took \(moved) after a move and \(still) without a change")
        check(moved < .milliseconds(16), "Recording a move of 100 cards on a canvas with 525 fits in one frame at 60 Hz")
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

        defer { preferScrollBars(NSScroller.preferredScrollerStyle) }
        for always in [false,true] {
            let name = always ? " with scroll bars always on" : ""
            cards = try setUp()
            let card = cards.selected, text = card.shape.text
            let bar = CGRect(x:text.maxX-14,y:text.minY,width:14,height:text.height)
            let words = CGRect(x:text.minX,y:text.minY,width:text.width-16,height:text.height)
            board.hovered = card
            card.use()
            if always { preferScrollBars(.legacy) }
            let editor = card.use().editor, idle = try capture()
            func lines() -> CGFloat { editor.layoutManager!.usedRect(for:editor.textContainer!).height }
            let height = lines()
            swipe(Array(repeating:middle(card),count:10),0,0,drift:0)
            try check(idle.looksLike(capture(),card,text), "Resting two fingers on the selected card shows no scroll bar" + name)
            swipe(Array(repeating:middle(card),count:10),0,-10)
            let scrolled = try capture()
            check(!idle.looksLike(scrolled,card,bar), "Scrolling the selected card shows its scroll bar" + name)
            check(offset(card) > 80 && lines() == height, "Scrolling moves the text without wrapping it again" + name)
            card.arrange()
            settle()
            try check(idle.looksLike(capture(),card,bar) && scrolled.looksLike(capture(),card,words), "Laying out a scrolled card hides its scroll bar and keeps the text still" + name)
            board.hovered = nil
            card.removeControlsIfUnused()
            settle()
            try check(card.controls == nil && scrolled.looksLike(capture(),card,words), "A scrolled card keeps its text still when the pointer leaves" + name)
            board.hovered = card
            card.use()
            card.render()
            settle()
            try check(idle.looksLike(capture(),card,bar) && scrolled.looksLike(capture(),card,words), "Hovering over a scrolled card keeps the text still and shows no scroll bar" + name)
        }
    }

    /// Only typing and scrolling may move the text of a card, and only scrolling may show its scroll bar.
    private static func testStillText() throws {
        // At a fractional zoom AppKit makes a text view a fraction of a point wider than its card asks for.
        // The last word of this line fits only in the wider one.
        let line = (10...40).lazy.flatMap { a in (1...60).lazy.map { String(repeating:"n",count:a) + " " + String(repeating:"i",count:$0) } }
            .first { (382.05...382.25).contains(Markdown.render($0,size:readingSize).size().width) }!
        let long = line + (1...60).map { "\n\nParagraph \($0) has enough words to continue on a second line of the card." }.joined()
        let link = "https://example.com/a/long/path/that/needs/more/lines/than/the/card/can/show"
        defer { preferScrollBars(NSScroller.preferredScrollerStyle) }
        let paragraph = "A paragraph with enough words to continue on a second line of the card."
        for (type,text,width,height) in [("text",long,420,460),("text",paragraph,420,460),("link",link,248,100)] {
            for zoom in [0.82, 0.836, 1.0] {
                for always in [false,true] {
                    let node: Record = ["id":"a", "type":type, fields[type]!:text, "x":0, "y":0, "width":width, "height":height]
                    try board.load(JSONSerialization.data(withJSONObject:["nodes":[node], "edges":[]]))
                    board.zoom(by:zoom/board.scale,at:CGPoint(x:512,y:330))
                    settle()
                    let card = board.cards[0], area = card.shape.text
                    let name = "\(text == long ? "long text" : type) at \(zoom)x" + (always ? " with scroll bars always on" : "")
                    func leave() { board.hovered = nil; card.removeControlsIfUnused(); settle(); card.removeControlsIfUnused() }
                    func hover() {
                        board.hovered = card
                        card.use()
                        if always { preferScrollBars(.legacy) }
                        settle()
                    }
                    leave()
                    let idle = try capture()
                    func checkStill(_ action: String) throws {
                        try check(idle.looksLike(capture(),card,area), "\(action) keeps the text still and shows no scroll bar: \(name)")
                    }
                    hover()
                    try checkStill("Hovering")
                    click(at:card.convert(CGPoint(x:area.midX,y:area.minY+12),to:nil))
                    try checkStill("Clicking")
                    leave()
                    card.dropPicture()
                    card.drawIfNeeded()
                    hover()
                    try checkStill("Hovering before the picture is ready")
                    card.render()
                    settle()
                    try checkStill("Finishing an answer under the pointer")
                    leave()
                    try checkStill("Leaving")
                }
            }
        }

        // The last card is a link with more text than it can show.
        let editor = board.cards[0].use().editor
        mapWindow.makeFirstResponder(editor)
        editor.setSelectedRange(NSRange(location:(link as NSString).length,length:0))
        editor.insertText("/end",replacementRange:editor.selectedRange())
        settle()
        check(editor.enclosingScrollView!.contentView.bounds.minY > 0, "Typing scrolls to the insertion point")
    }

    /// Tells this process alone what macOS tells every app when the setting for showing scroll bars changes.
    private static func preferScrollBars(_ style: NSScroller.Style) {
        NotificationCenter.default.post(name:NSScroller.preferredScrollerStyleDidChangeNotification,object:nil,
                                        userInfo:["NSScrollerStyle":style.rawValue])
    }

    private static func mouse(_ type: NSEvent.EventType, at point: CGPoint, in window: NSWindow = mapWindow, count:Int = 1) -> NSEvent {
        NSEvent.mouseEvent(with:type, location:point, modifierFlags:[], timestamp:ProcessInfo.processInfo.systemUptime,
                           windowNumber:window.windowNumber, context:nil, eventNumber:1, clickCount:count, pressure:1)!
    }

    private static func click(_ card: Card, _ name: String = "expand", whileHeld: (@MainActor () throws -> Void)? = nil) {
        let button = card.shape.button(name)
        click(at:card.convert(CGPoint(x:button.midX,y:button.midY),to:nil),whileHeld:whileHeld)
    }

    private static func click(at point: CGPoint, whileHeld: (@MainActor () throws -> Void)? = nil) {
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
    /// The live text and the picture round colors a little differently. Text in another place differs by more than 100.
    @MainActor func looksLike(_ other: NSBitmapImageRep, _ card: Card, _ rect: CGRect) -> Bool {
        zip(pixels(card,rect),other.pixels(card,rect)).allSatisfy { abs(Int($0)-Int($1)) <= 8 }
    }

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
