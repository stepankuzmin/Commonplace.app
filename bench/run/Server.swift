import AppKit
import Network

/// Stands in for OpenRouter: streams the same long answer to every question.
final class Server: @unchecked Sendable {
    static let seconds = 3.0
    private let listener: NWListener
    private let lock = NSLock()
    private var streamed: ClosedRange<Double>?

    /// When the last answer started and ended.
    var lastAnswer: ClosedRange<Double>? { lock.withLock { streamed } }
    var url: URL { URL(string: "http://127.0.0.1:\(listener.port!.rawValue)/")! }

    init() async throws {
        let parameters = NWParameters.tcp
        parameters.requiredLocalEndpoint = .hostPort(host: "127.0.0.1", port: .any)
        listener = try NWListener(using: parameters)
        listener.newConnectionHandler = { [self] connection in
            connection.start(queue: .global(qos: .userInitiated))
            connection.receive(minimumIncompleteLength: 1, maximumLength: 1 << 20) { _, _, _, _ in
                Task { await self.answer(connection) }
            }
        }
        listener.start(queue: .global())
        while listener.port == nil || listener.port == .any { try await Task.sleep(for: .milliseconds(5)) }
    }

    private func answer(_ connection: NWConnection) async {
        let start = CACurrentMediaTime()
        send("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n", on: connection)
        let text = Array((1...4).map { Canvas.answer("stream-\($0)") }.joined(separator: "\n\n"))
        let steps = Int(Self.seconds * 50)
        for step in 0..<steps {
            let piece = String(text[(text.count * step / steps)..<(text.count * (step + 1) / steps)])
            let event = try! JSONSerialization.data(withJSONObject: ["choices": [["delta": ["content": piece]]]])
            send("data: " + String(decoding: event, as: UTF8.self) + "\n\n", on: connection)
            try? await Task.sleep(for: .seconds(max(0, start + Double(step + 1) / 50 - CACurrentMediaTime())))
        }
        connection.send(content: Data("data: [DONE]\n\n".utf8), isComplete: true, completion: .idempotent)
        lock.withLock { streamed = start...CACurrentMediaTime() }
    }

    private func send(_ text: String, on connection: NWConnection) {
        connection.send(content: Data(text.utf8), completion: .idempotent)
    }
}
