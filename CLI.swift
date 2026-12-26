import Foundation

@MainActor enum CLI {
    static let usage = "Usage: mindmap ask FILE.canvas \"Question\" [claude|codex|openrouter]"

    static func run(_ args: [String]) async throws {
        if args == ["--help"] { print(usage); return }
        guard (3...4).contains(args.count), args[0] == "ask",
              args[1].lowercased().hasSuffix(".canvas"),
              !args[2].trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            throw Router.error(usage)
        }
        var selected = provider
        if args.count == 4 {
            let names = ["codex":"Codex", "claude":"Claude Code", "openrouter":"OpenRouter"]
            guard let name = names[args[3]] else { throw Router.error(usage) }
            selected = name
        }
        let url = URL(fileURLWithPath: args[1]).standardizedFileURL.resolvingSymlinksInPath()
        let exists = FileManager.default.fileExists(atPath:url.path)
        let original = exists ? try Data(contentsOf:url) : nil
        var document: Record = [:]
        if let original {
            guard let parsed = try JSONSerialization.jsonObject(with:original) as? Record else {
                throw Router.error("Invalid canvas.")
            }
            document = parsed
        }
        guard var nodes = (document["nodes"] ?? [Record]()) as? [Record],
              (document["edges"] ?? [Record]()) is [Record] else { throw Router.error("Invalid canvas.") }
        var x = 0
        for node in nodes {
            guard let left = node["x"] as? Int, let width = node["width"] as? Int,
                  width > 0, left <= Int.max - width - 64 else { throw Router.error("Invalid canvas geometry.") }
            x = max(x, left + width + 64)
        }
        var answer = ""
        try await Router.answer(question:args[2], source:"", selection:"", selected:selected) { answer += $0 }
        nodes.append(["id":UUID().uuidString, "type":"text", "x":x, "y":0, "width":420, "height":460,
                      "mindMapQuestion":args[2], "text":"# " + args[2] + "\n\n" + answer])
        document["nodes"] = nodes
        let bytes = try JSONSerialization.data(withJSONObject:document, options:[.prettyPrinted,.withoutEscapingSlashes])
        if let original {
            guard try Data(contentsOf:url) == original else {
                print(answer)
                throw Router.error("The canvas changed. The answer was printed and the file was left alone.")
            }
            try bytes.write(to:url,options:.atomic)
        } else {
            try bytes.write(to:url,options:.withoutOverwriting)
        }
        print(answer)
    }
}
