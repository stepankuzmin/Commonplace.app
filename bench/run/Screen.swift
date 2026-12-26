import AppKit
import ScreenCaptureKit

/// A picture the display showed, and when it showed it. Times use the same clock as `CACurrentMediaTime()`.
struct Frame {
    let time: Double
    let pixels: Data
}

/// Records every new picture that macOS puts on the display.
final class Screen: NSObject, SCStreamOutput, @unchecked Sendable {
    private let lock = NSLock()
    private var recorded: [Frame] = []
    private var previous = Data()
    private let keepPixels: Bool
    private var stream: SCStream?

    var frames: [Frame] { lock.withLock { recorded } }

    static func record(window: CGWindowID) async throws -> Screen {
        let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
        guard let target = content.windows.first(where: { $0.windowID == window }) else {
            throw Failure("The MindMap window is not on screen.")
        }
        return try await Screen(keepPixels: false).start(SCContentFilter(desktopIndependentWindow: target), area: nil)
    }

    /// Records one area of the main display, so it also sees a window that opens later.
    static func record(area: CGRect) async throws -> Screen {
        let content = try await SCShareableContent.current
        guard let display = content.displays.first(where: { $0.displayID == CGMainDisplayID() }) else {
            throw Failure("There is no display to record.")
        }
        return try await Screen(keepPixels: true).start(SCContentFilter(display: display, excludingWindows: []), area: area)
    }

    private init(keepPixels: Bool) { self.keepPixels = keepPixels }

    private func start(_ filter: SCContentFilter, area: CGRect?) async throws -> Screen {
        let configuration = SCStreamConfiguration()
        configuration.width = 1024
        configuration.height = 732
        configuration.minimumFrameInterval = .zero
        configuration.queueDepth = 8
        configuration.showsCursor = false
        if let area { configuration.sourceRect = area }
        let stream = SCStream(filter: filter, configuration: configuration, delegate: nil)
        try stream.addStreamOutput(self, type: .screen, sampleHandlerQueue: DispatchQueue(label: "frames", qos: .userInteractive))
        try await stream.startCapture()
        self.stream = stream
        return self
    }

    func stop() async throws { try await stream?.stopCapture() }

    func stream(_ stream: SCStream, didOutputSampleBuffer buffer: CMSampleBuffer, of type: SCStreamOutputType) {
        guard let info = (CMSampleBufferGetSampleAttachmentsArray(buffer, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]])?.first,
              info[.status] as? Int == SCFrameStatus.complete.rawValue,
              let shown = info[.displayTime] as? UInt64 else { return }
        guard let image = buffer.imageBuffer else { return }
        CVPixelBufferLockBaseAddress(image, .readOnly)
        let pixels = Data(bytes: CVPixelBufferGetBaseAddress(image)!, count: CVPixelBufferGetDataSize(image))
        CVPixelBufferUnlockBaseAddress(image, .readOnly)
        // macOS also sends frames in which nothing changed.
        guard pixels != previous else { return }
        previous = pixels
        let frame = Frame(time: CMClockMakeHostTimeFromSystemUnits(shown).seconds, pixels: keepPixels ? pixels : Data())
        lock.withLock { recorded.append(frame) }
    }

    /// The first frame shown after `time`.
    func frame(after time: Double, timeout: Double = 5) async throws -> Double {
        while CACurrentMediaTime() < time + timeout {
            if let frame = frames.first(where: { $0.time > time }) { return frame.time }
            try await Task.sleep(for: .milliseconds(1))
        }
        throw Failure("The window did not change within \(timeout) s of the input.")
    }

    /// When 95% of the area first looked the way it ended up. The rest leaves room for the scroll bars,
    /// which every card shows for a moment and then fades out.
    func finalPictureTime() throws -> Double {
        let all = frames
        guard let last = all.last else { throw Failure("Nothing changed on screen.") }
        let firstMatch = all.lastIndex { !same($0.pixels, last.pixels) }.map { $0 + 1 } ?? 0
        return all[firstMatch].time
    }

    private func same(_ a: Data, _ b: Data) -> Bool {
        var different = 0
        for i in stride(from: 0, to: min(a.count, b.count), by: 4) where abs(Int(a[i]) - Int(b[i])) > 8 { different += 1 }
        return different * 4 * 20 < a.count
    }
}
