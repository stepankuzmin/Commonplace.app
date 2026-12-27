import AppKit

struct Failure: LocalizedError {
    let errorDescription: String?
    init(_ message: String) { errorDescription = message }
}

/// A running copy of the benchmark build, driven with the same events a mouse, trackpad and keyboard send.
@MainActor final class App {
    let process: NSRunningApplication
    let requested: Double
    private let log: URL
    private(set) var window: CGWindowID = 0
    private(set) var frame = CGRect.zero

    private init(_ process: NSRunningApplication, requested: Double, log: URL) {
        self.process = process
        self.requested = requested
        self.log = log
    }

    static func launch(_ bundle: URL, opening canvas: URL, server: URL) async throws -> App {
        let log = canvas.deletingPathExtension().appendingPathExtension("log")
        try Data().write(to: log)
        let configuration = NSWorkspace.OpenConfiguration()
        configuration.createsNewApplicationInstance = true
        configuration.environment = ["MINDMAP_BENCH_LOG": log.path, "MINDMAP_BENCH_ENDPOINT": server.absoluteString]
        let requested = CACurrentMediaTime()
        let process = try await NSWorkspace.shared.open([canvas], withApplicationAt: bundle, configuration: configuration)
        let app = App(process, requested: requested, log: log)
        try await app.findWindow()
        return app
    }

    private func findWindow() async throws {
        let deadline = CACurrentMediaTime() + 30
        while CACurrentMediaTime() < deadline {
            let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
            for info in windows where info[kCGWindowOwnerPID as String] as? pid_t == process.processIdentifier {
                guard info[kCGWindowLayer as String] as? Int == 0, let number = info[kCGWindowNumber as String] as? CGWindowID,
                      let bounds = CGRect(dictionaryRepresentation: info[kCGWindowBounds as String] as! CFDictionary) else { continue }
                window = number
                frame = bounds
                return
            }
            try await Task.sleep(for: .milliseconds(5))
        }
        throw Failure("MindMap did not open a window within 30 s.")
    }

    /// When the main thread was busy, and the longest single step in that time.
    struct Busy {
        let time: ClosedRange<Double>
        let longestStep: Double
    }

    func busy() throws -> [Busy] {
        try String(contentsOf: log, encoding: .utf8).split(separator: "\n").compactMap { line in
            let numbers = line.split(separator: " ").compactMap { Double($0) }
            return numbers.count == 3 ? Busy(time: numbers[0]...numbers[1], longestStep: numbers[2]) : nil
        }
    }

    /// An input event as MindMap received it, and when the display showed the response. See bench/Presented.swift.
    struct Shown {
        let sent: Double
        let received: Double
        let type: Int
        /// When the transaction that handled the event reached the display. Zero if a later transaction in the same refresh replaced it.
        var time: Double?
    }

    func motion(_ kind: String, during range: ClosedRange<Double>) throws -> [Double] {
        try String(contentsOf: log.appendingPathExtension("frames"), encoding: .utf8).split(separator: "\n").compactMap { line in
            let parts = line.split(separator: " ")
            guard parts.count == 2, parts[0] == kind, let t = Double(parts[1]), range.contains(t) else { return nil }
            return t
        }
    }

    func shown() throws -> [Shown] {
        var events: [Int: Shown] = [:]
        for line in try String(contentsOf: log.appendingPathExtension("frames"), encoding: .utf8).split(separator: "\n") {
            let parts = line.split(separator: " ")
            guard parts.count >= 3, let id = Int(parts[1]) else { continue }
            if parts[0] == "event", parts.count == 5, let received = Double(parts[2]), let sent = Double(parts[3]), let type = Int(parts[4]) {
                events[id] = Shown(sent: sent, received: received, type: type)
            } else if parts[0] == "shown" { events[id]?.time = Double(parts[2]) }
        }
        return events.keys.sorted().map { events[$0]! }
    }

    /// Waits until the main thread has done nothing but blink a caret for half a second, which is longer than the autosave delay.
    func settle(timeout: Double = 60) async throws {
        let start = CACurrentMediaTime()
        while CACurrentMediaTime() < start + timeout {
            let isBusyNow = try !String(contentsOf: log, encoding: .utf8).hasSuffix("\n")
            let lastWork = try busy().last { $0.time.upperBound - $0.time.lowerBound > 0.001 }?.time.upperBound ?? start
            if !isBusyNow && CACurrentMediaTime() - max(start, lastWork) > 0.5 { return }
            try await Task.sleep(for: .milliseconds(20))
        }
        throw Failure("MindMap stayed busy for \(timeout) s.")
    }

    func checkFocus() throws {
        guard NSWorkspace.shared.frontmostApplication?.processIdentifier == process.processIdentifier else {
            throw Failure("MindMap lost focus, so this run does not count. Leave the Mac alone while the benchmark runs.")
        }
    }

    func quit() async throws {
        process.terminate()
        let deadline = CACurrentMediaTime() + 10
        while !process.isTerminated {
            guard CACurrentMediaTime() < deadline else {
                process.forceTerminate()
                throw Failure("MindMap did not quit within 10 s.")
            }
            try await Task.sleep(for: .milliseconds(20))
        }
    }

    // MARK: Input

    // Pointer events take the real route through macOS and act on the window under the pointer.
    // Keys go to MindMap only, so they can never end up in another app.

    /// Where "Fit Canvas" puts the middle of the canvas, which is where every test canvas has a card to drag.
    /// Board.fit() leaves 46 points for the toolbar, and the title bar takes 32.
    var canvasCenter: CGPoint { CGPoint(x: frame.midX, y: frame.maxY - (frame.height - 46 - 32) / 2) }

    @discardableResult func scroll(_ dx: Int32, _ dy: Int32, command: Bool = false) -> Double {
        let event = CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 2, wheel1: dy, wheel2: dx, wheel3: 0)!
        event.flags = command ? .maskCommand : []
        let time = CACurrentMediaTime()
        event.post(tap: .cghidEventTap)
        return time
    }

    func mouse(_ type: CGEventType, at point: CGPoint, movedBy dx: Int64 = 0, _ dy: Int64 = 0) {
        let event = CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: point, mouseButton: .left)!
        event.setIntegerValueField(.mouseEventDeltaX, value: dx)
        event.setIntegerValueField(.mouseEventDeltaY, value: dy)
        event.flags = []
        event.post(tap: .cghidEventTap)
    }

    @discardableResult func type(_ text: String) -> Double { press(0, text) }

    /// MindMap's menu ignores Command events that carry their own text, so these rely on the key alone.
    @discardableResult func press(_ key: Key, command: Bool = false) -> Double { press(key.rawValue, nil, command ? .maskCommand : []) }

    enum Key: CGKeyCode { case one = 18, zero = 29, enter = 36, tab = 48, escape = 53 }

    private func press(_ code: CGKeyCode, _ text: String?, _ flags: CGEventFlags = []) -> Double {
        let time = CACurrentMediaTime()
        for down in [true, false] {
            let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down)!
            event.flags = flags
            if let text { event.keyboardSetUnicodeString(stringLength: text.utf16.count, unicodeString: Array(text.utf16)) }
            event.postToPid(process.processIdentifier)
        }
        return time
    }
}
