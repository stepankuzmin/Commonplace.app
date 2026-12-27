import AppKit

/// What one run of a test measured. Delays have many samples per run, everything else has one.
struct Result {
    let measure: String
    let samples: [Double]
    /// The longest time the main thread could not react to input during the test, in milliseconds.
    let longestBlock: Double
}

@MainActor struct Tests {
    let bundle: URL
    let server: Server
    let folder: URL
    let interval = NSScreen.main!.minimumRefreshInterval

    static let names = ["launch", "open", "pan", "scroll", "zoom", "drag", "read", "tab", "type", "stream"]

    // MARK: Launch and open

    func launch(area: CGRect) async throws -> Result {
        let screen = try await Screen.record(area: area)
        let app = try await App.launch(bundle, opening: Canvas.write("small", to: folder), server: server.url)
        let result = try await ready(app, screen, since: app.requested, named: "launch")
        try await app.quit()
        return result
    }

    func open(area: CGRect) async throws -> Result {
        let app = try await App.launch(bundle, opening: Canvas.write("small", to: folder), server: server.url)
        try await app.settle()
        let large = try Canvas.write("large", to: folder)
        let screen = try await Screen.record(area: area)
        let start = CACurrentMediaTime()
        _ = try await NSWorkspace.shared.open([large], withApplicationAt: bundle, configuration: .init())
        let result = try await ready(app, screen, since: start, named: "open")
        try await app.quit()
        return result
    }

    /// Ready means the final picture is on screen and the main thread is free to react.
    private func ready(_ app: App, _ screen: Screen, since start: Double, named name: String) async throws -> Result {
        try await app.settle()
        try app.checkFocus()
        try await screen.stop()
        let shown = try screen.finalPictureTime()
        guard shown > start else { throw Failure("Nothing changed on screen during \(name).") }
        let free = try app.busy().first { $0.time.contains(shown) }?.time.upperBound ?? shown
        return Result(measure: "ready, s", samples: [max(shown, free) - start], longestBlock: try longestBlock(app, start...free))
    }

    // MARK: Smoothness

    func pan(_ app: App, _ screen: Screen) async throws -> [Result] {
        CGWarpMouseCursorPosition(app.canvasCenter)
        return try await smoothness("pan", app, screen, seconds: 1) { time in
            // A circle, so the canvas moves at the same speed in every frame.
            let angle = time * 2 * .pi
            let dx = Int32((10 * cos(angle)).rounded())
            app.scroll(dx == 0 ? 1 : dx, Int32((10 * sin(angle)).rounded()))
        }
    }

    func zoom(_ app: App, _ screen: Screen) async throws -> [Result] {
        CGWarpMouseCursorPosition(app.canvasCenter)
        return try await smoothness("zoom", app, screen, seconds: 1) { time in
            // In for 0.35 s, then out at half the speed.
            app.scroll(0, time < 0.35 ? 2 : -1, command: true)
        }
    }

    func drag(_ app: App, _ screen: Screen, canvas: URL) async throws -> [Result] {
        let before = try Data(contentsOf: canvas)
        var point = app.canvasCenter
        CGWarpMouseCursorPosition(point)
        try await Task.sleep(for: .milliseconds(300)) // Let the pointer arrive before it presses.
        app.mouse(.leftMouseDown, at: point)
        defer { app.mouse(.leftMouseUp, at: point) }
        let results = try await smoothness("drag", app, screen, seconds: 0.8) { time in
            let angle = time * 2 * .pi
            let dx = (6 * cos(angle)).rounded(), dy = (6 * sin(angle)).rounded()
            point.x += dx
            point.y += dy
            app.mouse(.leftMouseDragged, at: point, movedBy: Int64(dx), Int64(dy))
        }
        guard try positions(canvas) != positions(before) else {
            throw Failure("The drag did not move a card. Check App.canvasCenter against Board.fit(). The window is at \(app.frame), the display is \(NSScreen.main!.frame.size).")
        }
        return results
    }

    /// Selects a card, then scrolls its text down and back up.
    func read(_ app: App, _ screen: Screen) async throws -> [Result] {
        // 150 points below the middle, every test canvas has the text of a card.
        let point = CGPoint(x: app.canvasCenter.x, y: app.canvasCenter.y + 150)
        CGWarpMouseCursorPosition(point)
        try await Task.sleep(for: .milliseconds(300))
        app.mouse(.leftMouseDown, at: point)
        app.mouse(.leftMouseUp, at: point)
        try await app.settle()
        return try await smoothness("read", app, screen, seconds: 1) { time in app.scroll(0, time < 0.5 ? -6 : 6) }
    }

    private func positions(_ file: URL) throws -> [String: [Int]] { try positions(Data(contentsOf: file)) }
    private func positions(_ canvas: Data) throws -> [String: [Int]] {
        let nodes = (try JSONSerialization.jsonObject(with: canvas) as! [String: Any])["nodes"] as! [[String: Any]]
        return Dictionary(uniqueKeysWithValues: nodes.map { ($0["id"] as! String, [$0["x"] as! Int, $0["y"] as! Int]) })
    }

    /// Check for continuous state changes and report marker timing separately.
    private func smoothness(_ kind: String, _ app: App, _ screen: Screen, seconds: Double, input: (Double) -> Void) async throws -> [Result] {
        let start = CACurrentMediaTime()
        for step in 0..<Int(seconds * 120) {
            input(Double(step) / 120)
            try await Task.sleep(for: .seconds(max(0, start + Double(step + 1) / 120 - CACurrentMediaTime())), tolerance: .zero)
        }
        let end = CACurrentMediaTime()
        try await app.settle() // Includes the autosave that follows a change.
        guard screen.frames.contains(where: { $0.time > start }) else { throw Failure("The canvas did not move.") }
        let all = try shown(app, start...end)
        let changes = try app.motion(kind, during: start...end)
        guard !changes.isEmpty else { throw Failure("No \(kind) movement recorded.") }
        let samples = [start] + changes + [end]
        let gap = zip(samples, samples.dropFirst()).map { $1 - $0 }.max()!
        // A stopped gesture is an invalid trial even if its marker kept presenting.
        guard gap < seconds / 4 else { throw Failure("\(kind) stopped moving for \(Int(gap * 1000)) ms.") }
        let block = try longestBlock(app, start...CACurrentMediaTime())
        let state = Result(measure: "motion gap, ms", samples: [gap * 1000], longestBlock: block)
        // Estimate the normal presentation phase for the marker.
        let delays = all.filter { $0.time! > 0 }.map { $0.time! - $0.received }.sorted()
        guard !delays.isEmpty else { throw Failure("The display reported no input as shown. Check bench/Presented.swift.") }
        let onTime = delays[delays.count / 2]
        // The marker may initially report zero or an implausibly early timestamp.
        let events = Array(all.drop { $0.time! - $0.received < onTime - interval / 2 })
        let times = events.map(\.time!).filter { $0 > 0 }
        func refresh(_ time: Double) -> Int { Int(((time - times[0]) / interval).rounded()) }
        // Compare due and observed marker refreshes separately from actual motion.
        let missed = Set(events.map { refresh($0.received + onTime) }).subtracting(times.map(refresh)).count
        return [state, Result(measure: "marker misses", samples: [Double(missed)], longestBlock: block), refreshes(events, block)]
    }

    /// The input events that MindMap received in a time range. Each has the time the display showed its response.
    private func shown(_ app: App, _ time: ClosedRange<Double>) throws -> [App.Shown] {
        let events = try app.shown().filter { time.contains($0.sent) }
        guard !events.isEmpty, events.allSatisfy({ $0.time != nil }) else {
            throw Failure("MindMap did not report when the display showed each input. Check bench/Presented.swift.")
        }
        return events
    }

    /// Rounded intervals between receipt and a positive marker timestamp.
    private func refreshes(_ events: [App.Shown], _ block: Double) -> Result {
        Result(measure: "marker, refreshes", samples: events.filter { $0.time! > 0 }.map { (($0.time! - $0.received) / interval).rounded() }, longestBlock: block)
    }

    // MARK: Input delay

    func scroll(_ app: App, _ screen: Screen) async throws -> [Result] {
        CGWarpMouseCursorPosition(app.canvasCenter)
        return try await delay(app, screen) { app.scroll($0 % 20 < 10 ? 30 : -30, 0) }
    }

    func tab(_ app: App, _ screen: Screen) async throws -> [Result] {
        app.press(.zero, command: true)
        try await app.settle()
        return try await delay(app, screen) { _ in app.press(.tab) }
    }

    func type(_ app: App, _ screen: Screen) async throws -> [Result] {
        app.press(.zero, command: true)
        app.press(.tab)
        app.press(.enter)
        try await app.settle()
        let text = Array("every word lands at once ")
        let results = try await delay(app, screen) { app.type(String(text[$0 % text.count])) }
        app.press(.escape)
        return results
    }

    /// The time from an input to the first new picture. Each input waits for the one before it to finish.
    private func delay(_ app: App, _ screen: Screen, input: (Int) -> Double) async throws -> [Result] {
        let start = CACurrentMediaTime()
        var samples: [Double] = []
        for step in 0..<20 {
            let sent = input(step)
            samples.append((try await screen.frame(after: sent) - sent) * 1000)
            // A random pause, so inputs land at every point between two refreshes.
            try await Task.sleep(for: .milliseconds(Int.random(in: 30...50)))
        }
        let end = CACurrentMediaTime()
        try await app.settle()
        let block = try longestBlock(app, start...CACurrentMediaTime())
        return [Result(measure: "input delay, ms", samples: samples, longestBlock: block), refreshes(try shown(app, start...end), block)]
    }

    // MARK: Streaming

    func stream(_ app: App, _ screen: Screen) async throws -> [Result] {
        let start = CACurrentMediaTime()
        app.press(.enter, command: true)
        try await app.settle()
        app.type("Why?")
        app.press(.enter)
        while server.lastAnswer.map({ $0.lowerBound < start }) ?? true {
            guard CACurrentMediaTime() < start + Server.seconds + 30 else { throw Failure("MindMap did not ask the test server.") }
            try await Task.sleep(for: .milliseconds(50))
        }
        try await app.settle()
        let block = try longestBlock(app, server.lastAnswer!)
        return [Result(measure: "longest block, ms", samples: [block], longestBlock: block)]
    }

    private func longestBlock(_ app: App, _ time: ClosedRange<Double>) throws -> Double {
        try app.busy().filter { $0.time.overlaps(time) }.map { $0.longestStep * 1000 }.max() ?? 0
    }
}
