import Foundation

/// The same test canvases every time: a grid of answers, each linked to a passage in the card on its left.
enum Canvas {
    static let sizes = ["small": (columns: 3, rows: 3), "large": (columns: 25, rows: 21)]

    static func write(_ size: String, to folder: URL) throws -> URL {
        let (columns, rows) = sizes[size]!
        var nodes: [[String: Any]] = [], edges: [[String: Any]] = []
        var middle: [String: Any] = [:]
        for column in 0..<columns {
            for row in 0..<rows {
                let id = "\(column)-\(row)"
                var node: [String: Any] = ["id": id, "type": "text", "x": column * 474, "y": row * 472,
                                           "width": 410, "height": 440, "text": answer(id)]
                if column == columns / 2 && row == rows / 2 {
                    // All header, so a press in the middle of the canvas always grabs this card.
                    node["y"] = row * 472 + 200
                    node["height"] = 40
                    middle = node
                } else {
                    nodes.append(node)
                }
                if column > 0 {
                    let parent = "\(column - 1)-\(row)"
                    edges.append(["id": "to-" + id, "fromNode": parent, "toNode": id, "mindMapSelection": passage(parent)])
                }
            }
        }
        nodes.append(middle) // Last, so it stays on top of the other cards.
        let file = folder.appendingPathComponent(size + ".canvas")
        try JSONSerialization.data(withJSONObject: ["nodes": nodes, "edges": edges], options: .sortedKeys).write(to: file)
        return file
    }

    static func passage(_ id: String) -> String { "the detail about \(id) that is worth a question" }

    /// About 2.4 KB of Markdown, a typical long answer.
    static func answer(_ id: String) -> String {
        let paragraph = "Maps help people **see how ideas connect** before they read every word. Each part stands alone, "
            + "but the *links* carry the meaning, and a reader can follow them in any order without losing the thread.\n\n"
        return "# Answer \(id)\n\n" + paragraph + "Here is " + passage(id) + ".\n\n"
            + (1...4).map { "## Part \($0)\n\n" + paragraph + paragraph
                + "- First point with `code`\n- Second point with a [link](https://example.com)\n- Third point\n\n" }.joined()
            + "```\nlet map = Map(cards: 12)\nmap.draw()\n```\n\n| Part | Size |\n| --- | --- |\n| Card | 410 |\n| Gap | 64 |\n"
    }
}
