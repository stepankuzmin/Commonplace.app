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
    let interval = 1 / Double(NSScreen.main!.maximumFramesPerSecond)

    static let names = ["launch", "open", "pan", "scroll", "zoom", "drag", "tab", "type", "stream"]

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
        return try await smoothness(app, screen, seconds: 1) { time in
            // A circle, so the canvas moves at the same speed in every frame.
            let angle = time * 2 * .pi
            let dx = Int32((10 * cos(angle)).rounded())
            app.scroll(dx == 0 ? 1 : dx, Int32((10 * sin(angle)).rounded()))
        }
    }

    func zoom(_ app: App, _ screen: Screen) async throws -> [Result] {
        CGWarpMouseCursorPosition(app.canvasCenter)
        return try await smoothness(app, screen, seconds: 1.1) { time in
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
        let results = try await smoothness(app, screen, seconds: 0.8) { time in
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

    private func positions(_ file: URL) throws -> [String: [Int]] { try positions(Data(contentsOf: file)) }
    private func positions(_ canvas: Data) throws -> [String: [Int]] {
        let nodes = (try JSONSerialization.jsonObject(with: canvas) as! [String: Any])["nodes"] as! [[String: Any]]
        return Dictionary(uniqueKeysWithValues: nodes.map { ($0["id"] as! String, [$0["x"] as! Int, $0["y"] as! Int]) })
    }

    /// Sends 120 inputs a second and looks for refreshes of the display that got no new picture.
    private func smoothness(_ app: App, _ screen: Screen, seconds: Double, input: (Double) -> Void) async throws -> [Result] {
        let start = CACurrentMediaTime()
        for step in 0..<Int(seconds * 120) {
            input(Double(step) / 120)
            try await Task.sleep(for: .seconds(max(0, start + Double(step + 1) / 120 - CACurrentMediaTime())), tolerance: .zero)
        }
        let end = CACurrentMediaTime()
        try await app.settle() // Includes the autosave that follows a change.
        let shown = screen.frames.map(\.time).filter { $0 > start }
        guard let first = shown.first else { throw Failure("The canvas did not move.") }
        // If nothing new appeared until the movement was over, all of it was late.
        let times = (first > end ? [start] : []) + shown.filter { $0 <= end } + shown.filter { $0 > end }.prefix(1)
        let gaps = zip(times, times.dropFirst()).map { $1 - $0 }
        let late = gaps.map { max(0, $0 - interval) }.filter { $0 > interval / 2 }
        let block = try longestBlock(app, start...CACurrentMediaTime())
        return [Result(measure: "dropped frames", samples: [late.reduce(0) { $0 + ($1 / interval).rounded() }], longestBlock: block),
                Result(measure: "late frames, ms/s", samples: [late.reduce(0, +) * 1000 / (times.last! - start)], longestBlock: block)]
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
        try await app.settle()
        return [Result(measure: "input delay, ms", samples: samples, longestBlock: try longestBlock(app, start...CACurrentMediaTime()))]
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
