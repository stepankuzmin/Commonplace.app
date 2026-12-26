import AppKit
import PDFKit
import UniformTypeIdentifiers

@preconcurrency @MainActor final class Transfer: NSObject {
    private let input = NSMenu(title: "Import")
    private let output = NSMenu(title: "Export")
    private var prompt: NSPopover?
    private var address = NSTextField()

    func install() {
        for menu in [input, output] {
            fileMenu.addItem(withTitle: menu.title, action: nil, keyEquivalent: "").submenu = menu
        }
        func add(_ menu: NSMenu, _ title: String, _ action: Selector) {
            menu.addItem(withTitle: title, action: action, keyEquivalent: "").target = self
        }
        add(input, "PDF…", #selector(pdf))
        add(input, "Markdown…", #selector(markdown))
        add(input, "Clipboard", #selector(paste))
        add(input, "Webpage URL…", #selector(web))
        add(output, "Copy Document as Markdown", #selector(copyDocument))
        add(output, "Copy Trail as Markdown", #selector(copyTrail))
        add(output, "HTML Snapshot…", #selector(html))
    }

    @objc func imports() { input.popUp(positioning: nil, at: NSEvent.mouseLocation, in: nil) }
    @objc func exports() { output.popUp(positioning: nil, at: NSEvent.mouseLocation, in: nil) }

    private func failure(_ text: String) -> NSError {
        NSError(domain: "Transfer", code: 1, userInfo: [NSLocalizedDescriptionKey: text])
    }

    func receive(_ text: String) {
        guard !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            files.report(failure("No readable text to import."))
            return
        }
        board.importDocument(text)
    }

    @objc private func paste() { receive(NSPasteboard.general.string(forType: .string) ?? "") }
    @objc private func pdf() { pick([.pdf]) }
    @objc private func markdown() {
        pick(["md", "markdown", "mdown"].compactMap { UTType(filenameExtension: $0) })
    }

    private func pick(_ types: [UTType]) {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = types
        panel.begin { result in
            guard result == .OK, let url = panel.url else { return }
            do { self.receive(try self.read(url)) }
            catch { files.report(error) }
        }
    }

    func read(_ url: URL) throws -> String {
        if url.pathExtension.lowercased() != "pdf" {
            return try String(contentsOf: url, encoding: .utf8)
        }
        guard let document = PDFDocument(url: url), !document.isLocked else {
            throw failure("Cannot read this PDF. Check that it is unlocked.")
        }
        return (0..<document.pageCount).compactMap { document.page(at: $0)?.string }.joined(separator: "\n\n")
    }

    @objc private func web() {
        let view = NSView(frame: NSRect(x: 0, y: 0, width: 380, height: 54))
        address = NSTextField(frame: NSRect(x: 12, y: 15, width: 275, height: 24))
        address.usesSingleLineMode = true
        address.cell?.isScrollable = true
        address.placeholderString = "https://example.com"
        address.target = self
        address.action = #selector(fetchPage)
        view.addSubview(address)
        let button = NSButton(title: "Import", target: self, action: #selector(fetchPage))
        button.frame = NSRect(x: 290, y: 12, width: 84, height: 30)
        view.addSubview(button)
        let controller = NSViewController()
        controller.view = view
        let popover = NSPopover()
        popover.behavior = .transient
        popover.contentViewController = controller
        prompt = popover
        popover.show(relativeTo: NSRect(x: board.visibleRect.midX, y: board.visibleRect.midY, width: 1, height: 1), of: board, preferredEdge: .minY)
        address.window?.makeFirstResponder(address)
    }

    @objc private func fetchPage() {
        guard let url = URL(string: address.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)),
              ["http", "https"].contains(url.scheme?.lowercased() ?? ""), url.host != nil,
              url.user == nil, url.password == nil else {
            files.report(failure("Enter an HTTP or HTTPS webpage URL."))
            return
        }
        prompt?.close()
        Task {
            do {
                let config = URLSessionConfiguration.ephemeral
                config.urlCredentialStorage = nil
                let session = URLSession(configuration: config)
                defer { session.finishTasksAndInvalidate() }
                let (data, response) = try await session.data(from: url)
                guard let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode),
                      ["text/html", "application/xhtml+xml", "text/plain"].contains(http.mimeType ?? "") else {
                    throw failure("Could not load a readable webpage.")
                }
                let text = try await webpage(data, plain: http.mimeType == "text/plain")
                receive("[Source](\((response.url ?? url).absoluteString))\n\n" + text)
            } catch { files.report(error) }
        }
    }

    nonisolated static func pageText(_ data: Data) throws -> String {
        let doc = try XMLDocument(data: data, options: [.documentTidyHTML, .nodeLoadExternalEntitiesNever])
        for node in try doc.nodes(forXPath: "//script|//style|//noscript|//nav|//template") { node.detach() }
        let body = try doc.nodes(forXPath: "//main").first ?? doc.nodes(forXPath: "//article").first ?? doc.nodes(forXPath: "//body").first
        for node in try body?.nodes(forXPath: ".//p|.//div|.//li|.//br|.//h1|.//h2|.//h3") ?? [] {
            (node as? XMLElement)?.addChild(XMLNode.text(withStringValue: "\n\n") as! XMLNode)
        }
        return body?.stringValue ?? ""
    }

    func webpage(_ data: Data, plain: Bool) async throws -> String {
        let text = try await Task.detached {
            plain ? String(decoding: data, as: UTF8.self) : try Transfer.pageText(data)
        }.value
        guard !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            throw failure("No readable text on this webpage.")
        }
        return text
    }

    func document(_ cards: [Card]) throws -> String {
        guard !cards.isEmpty else { throw failure("Select a card to copy.") }
        return cards.map(\.raw).joined(separator: "\n\n---\n\n")
    }

    private func copy(_ cards: [Card]) {
        do {
            let text = try document(cards)
            let pasteboard = NSPasteboard.general
            pasteboard.clearContents()
            if !pasteboard.setString(text, forType: .string) { throw failure("Copy failed.") }
        } catch { files.report(error) }
    }

    @objc private func copyDocument() { copy(board.focused.map { [$0] } ?? []) }
    @objc private func copyTrail() { copy(board.focused.map { board.trail($0) } ?? []) }

    @objc private func html() {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = "Snapshot.html"
        panel.allowedContentTypes = [.html]
        panel.begin { result in
            guard result == .OK, let url = panel.url else { return }
            do { try self.snapshot().write(to: url, options: .atomic) }
            catch { files.report(error) }
        }
    }

    func snapshot() throws -> Data {
        let children = Dictionary(grouping: board.links, by: { $0.0.id })
        let targets = Set(board.links.map { $0.1.id })
        guard let root = board.cards.first(where: { !$0.group && !targets.contains($0.id) })
                ?? board.cards.first(where: { !$0.group }) ?? board.cards.first else {
            throw failure("Add a card before exporting.")
        }
        func title(_ card: Card) -> String {
            let line = card.raw.split(whereSeparator: \.isNewline).first.map(String.init) ?? ""
            return card.data["mindMapQuestion"] as? String ?? String(line.drop(while: { $0 == "#" || $0 == " " }).prefix(100))
        }
        func escape(_ value: String) -> String {
            value.replacingOccurrences(of: "&", with: "&amp;").replacingOccurrences(of: "<", with: "&lt;")
                .replacingOccurrences(of: ">", with: "&gt;").replacingOccurrences(of: "\"", with: "&quot;")
        }
        var page = """
        <!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width">
        <title>\(escape(title(root)))</title>
        <style>body{max-width:48rem;margin:auto;padding:2rem;font:17px/1.6 system-ui;color:#262626}
        article{border-top:1px solid #ccc;padding:1rem 0}pre{white-space:pre-wrap;overflow-wrap:anywhere;font:inherit}
        a{color:#4054aa;margin-right:1em}</style>
        """
        for card in board.cards {
            page += "<article id=\"\(escape(card.id))\"><pre>\(escape(card.raw))</pre>"
            for (_, child) in children[card.id] ?? [] {
                page += "<a href=\"#\(escape(child.id))\">\(escape(title(child)))</a>"
            }
            page += "</article>"
        }
        return Data(page.utf8)
    }
}
