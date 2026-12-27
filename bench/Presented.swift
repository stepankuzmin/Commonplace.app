import AppKit
import Metal

/// Benchmark only. A presented marker times the drawable, even when the canvas stays still.
/// Record model changes separately so a frozen gesture cannot pass on marker timing alone.
@MainActor enum Presented {
    private static let device = MTLCreateSystemDefaultDevice()!
    private static let queue = device.makeCommandQueue()!
    private static let layer = CAMetalLayer()
    private static var log: FileHandle!
    private static var count = 0
    private nonisolated static let lock = NSLock()
    private nonisolated(unsafe) static var lines: [String] = []
    private nonisolated(unsafe) static var flushing = false

    static func install(in view: NSView, log path: String) {
        FileManager.default.createFile(atPath: path, contents: nil)
        log = FileHandle(forWritingAtPath: path)
        layer.device = device
        layer.pixelFormat = .bgra8Unorm
        layer.presentsWithTransaction = true
        layer.frame = CGRect(x: 0, y: 0, width: 1, height: 1)
        layer.drawableSize = CGSize(width: 1, height: 1)
        layer.zPosition = 1000
        view.layer!.addSublayer(layer)
        _ = NSEvent.addLocalMonitorForEvents(matching: [.scrollWheel, .leftMouseDown, .leftMouseDragged, .magnify, .keyDown]) { event in
            count += 1
            let id = count
            write("event \(id) \(CACurrentMediaTime()) \(event.timestamp) \(event.type.rawValue)")
            present { time in write("shown \(id) \(time)") }
            return event
        }
    }

    private static var origin = CGPoint.zero
    private static var scale: CGFloat = 0
    private static var position = CGPoint.zero
    private static var offset: CGFloat = 0

    /// The fixture puts the dragged card last. Sample after AppKit has handled deferred scrolling.
    static func sampleMotion(_ now: Double) {
        let view = board.bounds.origin
        let card = board.cards.last?.frame.origin ?? .zero
        let text = board.hovered?.controls?.scroll.contentView.bounds.minY ?? 0
        if origin != view { write("pan \(now)"); origin = view }
        if scale != board.scale { write("zoom \(now)"); scale = board.scale }
        if position != card { write("drag \(now)"); position = card }
        if offset != text { write("read \(now)"); offset = text }
    }

    private static func present(_ shown: @escaping @Sendable (Double) -> Void) {
        guard let drawable = layer.nextDrawable(), let buffer = queue.makeCommandBuffer() else { return }
        let pass = MTLRenderPassDescriptor()
        pass.colorAttachments[0].texture = drawable.texture
        pass.colorAttachments[0].loadAction = .clear
        pass.colorAttachments[0].storeAction = .store
        buffer.makeRenderCommandEncoder(descriptor: pass)?.endEncoding()
        drawable.addPresentedHandler { shown($0.presentedTime) }
        buffer.commit()
        buffer.waitUntilScheduled()
        drawable.present()
    }

    /// Writes in batches a quarter of a second apart, so the log costs the main thread almost nothing while input arrives.
    private nonisolated static func write(_ line: String) {
        let first = lock.withLock {
            lines.append(line)
            defer { flushing = true }
            return !flushing
        }
        guard first else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) {
            let text = lock.withLock {
                defer { lines = []; flushing = false }
                return lines.joined(separator: "\n") + "\n"
            }
            MainActor.assumeIsolated { log.write(Data(text.utf8)) }
        }
    }
}
