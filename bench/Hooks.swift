import AppKit

/// Compiled only into the benchmark build. Sends questions to the benchmark's local server and logs when
/// the main thread was busy. Each line is "start end longest-step", in seconds. A line without an end means busy now.
@MainActor enum BenchHooks {
    static var busy = true
    static var stepSince = CACurrentMediaTime()
    static var longestStep = 0.0

    static func install() {
        History.folder = .temporaryDirectory.appending(path:"MindMap history \(ProcessInfo.processInfo.processIdentifier)")
        if CommandLine.arguments.contains("--test-cards") { CardTests.run() }
        let environment = ProcessInfo.processInfo.environment
        guard let path = environment["MINDMAP_BENCH_LOG"], let log = FileHandle(forWritingAtPath:path),
              let endpoint = environment["MINDMAP_BENCH_ENDPOINT"].flatMap(URL.init(string:)) else {
            fatalError("Start this build with `make bench`.")
        }
        Router.endpoint = endpoint
        Router.sessionKey = "bench"
        Presented.install(in:mapWindow.contentView!,log:path + ".frames")

        // The main thread is busy from the moment the run loop wakes until it is about to sleep again.
        // While busy it works in steps, and it can react to input only between two of them.
        // The orders put both observers outside Core Animation's own, so the time to draw and commit counts.
        func write(_ text:String) { log.write(Data(text.utf8)) }
        write("\(stepSince) ")
        let wakes = CFRunLoopObserverCreateWithHandler(nil,CFRunLoopActivity.afterWaiting.rawValue,true,.min) { _,_ in
            MainActor.assumeIsolated {
                busy = true
                longestStep = 0
                stepSince = CACurrentMediaTime()
                write("\(stepSince) ")
            }
        }
        let stepEnds: CFRunLoopActivity = [.entry,.beforeTimers,.beforeWaiting]
        let steps = CFRunLoopObserverCreateWithHandler(nil,stepEnds.rawValue,true,.max) { _,activity in
            MainActor.assumeIsolated {
                guard busy else { return }
                let now = CACurrentMediaTime()
                longestStep = max(longestStep,now - stepSince)
                stepSince = now
                guard activity == .beforeWaiting else { return }
                write("\(now) \(longestStep)\n")
                Presented.sampleMotion(now)
                busy = false
            }
        }
        for observer in [wakes,steps] { CFRunLoopAddObserver(CFRunLoopGetMain(),observer,.commonModes) }
    }
}
