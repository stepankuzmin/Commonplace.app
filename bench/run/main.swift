import AppKit

let runs = 5
let warmUps = 4
/// Each target applies to the median of the runs, to 99% of all inputs for delays, and to every run for motion gaps and marker misses.
let targets = ["ready, s": 0, "marker misses": 0, "marker, refreshes": 2, "input delay, ms": 33, "longest block, ms": 16.7]
let readyTargets = ["launch": 0.25, "open": 0.32]

@MainActor func measure() async throws {
    var arguments = Array(CommandLine.arguments.dropFirst())
    guard !arguments.isEmpty else { throw Failure("Usage: make bench [TESTS=\"\(Tests.names.joined(separator: " "))\"]") }
    let bundle = URL(fileURLWithPath: arguments.removeFirst())
    let selected = arguments.isEmpty ? Tests.names : arguments
    if let unknown = selected.first(where: { !Tests.names.contains($0) }) {
        throw Failure("There is no test called \(unknown). Tests: \(Tests.names.joined(separator: ", ")).")
    }
    try checkMac()

    let folder = FileManager.default.temporaryDirectory.appendingPathComponent("MindMap-bench-" + UUID().uuidString)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: folder) }
    let pointer = CGEvent(source: nil)!.location
    defer { CGWarpMouseCursorPosition(pointer) }
    let tests = Tests(bundle: bundle, server: try await Server(), folder: folder)
    var results: [String: [Result]] = [:]
    var order: [String] = []
    func add(_ test: String, _ canvas: String, _ result: Result) {
        let key = [test, canvas, result.measure].joined(separator: "|")
        if results[key] == nil { order.append(key) }
        results[key, default: []].append(result)
    }

    var area = CGRect.zero
    let startTests = Set(["launch", "open"])
    for _ in 0..<(startTests.isDisjoint(with: selected) ? 0 : warmUps) {
        let app = try await App.launch(bundle, opening: Canvas.write("small", to: folder), server: tests.server.url)
        area = app.frame
        try await app.settle()
        try await app.quit()
    }
    for run in 1...runs {
        note("Run \(run) of \(runs)")
        if selected.contains("launch") { add("launch", "small", try await tests.launch(area: area)) }
        if selected.contains("open") { add("open", "large", try await tests.open(area: area)) }
        for size in ["small", "large"] where !startTests.isSuperset(of: selected) {
            let canvas = try Canvas.write(size, to: folder)
            let app = try await App.launch(bundle, opening: canvas, server: tests.server.url)
            try await app.settle()
            let screen = try await Screen.record(window: app.window)
            for test in Tests.names where selected.contains(test) && !startTests.contains(test) {
                app.press(.one, command: true) // Fit Canvas, so every test starts from the same view.
                try await app.settle()
                try app.checkFocus()
                let measured = switch test {
                case "pan": try await tests.pan(app, screen)
                case "scroll": try await tests.scroll(app, screen)
                case "zoom": try await tests.zoom(app, screen)
                case "drag": try await tests.drag(app, screen, canvas: canvas)
                case "read": try await tests.read(app, screen)
                case "tab": try await tests.tab(app, screen)
                case "type": try await tests.type(app, screen)
                default: try await tests.stream(app, screen)
                }
                try app.checkFocus()
                measured.forEach { add(test, size, $0) }
            }
            try await screen.stop()
            try await app.quit()
        }
    }
    print(order.sorted { position($0) < position($1) }.reduce(header()) { $0 + "\n" + row($1, results[$1]!) })
}

/// Stops when the Mac's state would make the numbers wrong.
@MainActor func checkMac() throws {
    guard CGPreflightScreenCaptureAccess() else {
        throw Failure("Allow your terminal app in System Settings > Privacy & Security > Screen & System Audio Recording, then restart it.")
    }
    guard CGPreflightPostEventAccess() else {
        throw Failure("Allow your terminal app in System Settings > Privacy & Security > Accessibility, then restart it.")
    }
    let process = ProcessInfo.processInfo
    guard !process.isLowPowerModeEnabled else { throw Failure("Turn off Low Power Mode.") }
    guard process.thermalState == .nominal else { throw Failure("The Mac is too hot to give steady numbers. Let it cool down.") }
}

@MainActor func header() -> String {
    var size = 0
    sysctlbyname("hw.model", nil, &size, nil, 0)
    var model = [UInt8](repeating: 0, count: size)
    sysctlbyname("hw.model", &model, &size, nil, 0)
    let name = String(decoding: model.prefix { $0 != 0 }, as: UTF8.self)
    return "\(name), \(ProcessInfo.processInfo.operatingSystemVersionString), \(NSScreen.main!.maximumFramesPerSecond) Hz\n\n"
        + line(["TEST", "CANVAS", "MEASURE", "MEDIAN", "P99", "WORST", "TARGET", "", "MAIN THREAD, MS"])
}

@MainActor func position(_ key: String) -> Int {
    let parts = key.split(separator: "|")
    return Tests.names.firstIndex(of: String(parts[0]))! * 10 + (parts[1] == "small" ? 0 : 5) + (parts[2] == "marker, refreshes" ? 2 : parts[2] == "marker misses" ? 1 : 0)
}

@MainActor func row(_ key: String, _ results: [Result]) -> String {
    let parts = key.split(separator: "|").map(String.init)
    let samples = results.flatMap(\.samples).sorted()
    let median = samples[samples.count / 2]
    let p99 = samples[Int((Double(samples.count) * 0.99).rounded(.up)) - 1]
    let target = parts[2] == "motion gap, ms" ? 1500 * NSScreen.main!.minimumRefreshInterval : readyTargets[parts[0]] ?? targets[parts[2]]!
    let isDelay = parts[2].hasPrefix("input delay") || parts[2] == "marker, refreshes"
    let judged = isDelay ? p99 : ["marker misses", "motion gap, ms"].contains(parts[2]) ? samples.last! : median
    func text(_ value: Double) -> String { String(format: parts[2] == "ready, s" ? "%.2f" : "%.1f", value) }
    return line(parts + [text(median), isDelay ? text(p99) : "", text(samples.last!), text(target),
                         judged <= target ? "ok" : "MISS", String(format: "%.1f", results.map(\.longestBlock).max()!)])
}

func line(_ cells: [String]) -> String {
    zip(cells, [8, 8, 19, 9, 9, 9, 8, 6, 15]).map { $0.padding(toLength: $1, withPad: " ", startingAt: 0) }.joined()
}

func note(_ text: String) { FileHandle.standardError.write(Data((text + "\n").utf8)) }

_ = NSApplication.shared
do { try await measure() } catch {
    note(error.localizedDescription)
    for app in NSRunningApplication.runningApplications(withBundleIdentifier: "com.github.stepankuzmin.MindMap.Bench") { app.terminate() }
    exit(1)
}
