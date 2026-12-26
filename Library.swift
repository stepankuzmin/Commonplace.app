import AppKit

private final class Passage: NSTextView {
    weak var library: Library?

    override func mouseDown(with event: NSEvent) {
        super.mouseDown(with: event)
        library?.selectPassage()
    }

    override func keyDown(with event: NSEvent) {
        if composer.shortcut(event) { return }
        if event.keyCode == 53 {
            if composer.isHidden { library?.leave() } else { composer.cancel() }
            return
        }
        super.keyDown(with: event)
    }

}

private final class Destination: NSButton {
    weak var card: Card?
}

private final class Rows: NSView {
    override var isFlipped: Bool { true }
}

@preconcurrency @MainActor final class Library: NSObject {
    private(set) var reading = false
    private var documents = false
    private let page = NSView()
    private let passage = Passage()
    private let body = NSScrollView()
    private let path = NSScrollView()
    private let crumbs = NSView()
    private let side = NSView()
    private let heading = NSTextField(labelWithString: "")
    private let list = NSScrollView()
    private let rows = Rows()
    private let readItem = NSMenuItem()
    private let sideItem = NSMenuItem()
    private weak var current: Card?
    private var source = ""
    private var savedBounds = CGRect.zero
    private var savedSize = CGSize.zero
    private var savedScale: CGFloat = 1

    func install() {
        guard let host = board.superview, page.superview == nil else { return }
        let view = NSMenu(title: "View")
        menu.addItem(withTitle: "View", action: nil, keyEquivalent: "").submenu = view
        for (item, key, action) in [(readItem, "r", #selector(toggleReading)),
                                    (sideItem, "s", #selector(toggleSidebar))] {
            item.keyEquivalent = key
            item.keyEquivalentModifierMask = [.command, .control]
            item.target = self
            item.action = action
            view.addItem(item)
        }

        for panel in [page, side] {
            panel.isHidden = true
            panel.wantsLayer = true
            panel.layer?.backgroundColor = paper.cgColor
            host.addSubview(panel, positioned: .below, relativeTo: composer)
        }
        side.layer?.borderColor = rule.cgColor
        side.layer?.borderWidth = 1
        heading.font = .systemFont(ofSize: 14, weight: .semibold)
        side.addSubview(heading)
        side.addSubview(list)
        list.documentView = rows
        list.hasVerticalScroller = true
        for scroll in [body, list, path] {
            scroll.drawsBackground = false
            scroll.scrollerStyle = .overlay
            scroll.autohidesScrollers = true
        }
        let back = NSButton(title: "Back to Canvas", target: self, action: #selector(toggleReading))
        back.frame = CGRect(x: 10, y: 0, width: 134, height: 32)
        back.autoresizingMask = .minYMargin
        page.frame = board.frame
        back.frame.origin.y = page.bounds.height - 44
        page.addSubview(back)
        page.addSubview(path)
        path.documentView = crumbs
        path.hasHorizontalScroller = true
        page.addSubview(body)
        body.hasVerticalScroller = true
        passage.library = self
        passage.isEditable = false
        passage.drawsBackground = false
        passage.isVerticallyResizable = true
        passage.autoresizingMask = .width
        passage.textContainerInset = NSSize(width: 14, height: 12)
        passage.textContainer?.widthTracksTextView = true
        passage.textContainer?.containerSize.height = .greatestFiniteMagnitude
        body.documentView = passage

        board.postsFrameChangedNotifications = true
        NotificationCenter.default.addObserver(self, selector: #selector(arrange),
            name: NSView.frameDidChangeNotification, object: board)
        NotificationCenter.default.addObserver(self, selector: #selector(syncSelection),
            name: NSTextView.didChangeSelectionNotification, object: passage)
        refresh()
    }

    @objc func toggleReading() {
        if reading { leave(); return }
        guard let card = board.focused ?? board.cards.first else { return }
        if card.editing && card.field == "text" { card.toggle() }
        savedBounds = board.bounds
        savedSize = board.frame.size
        savedScale = board.scale
        reading = true
        if board.focused == nil { board.navigate(card) }
        refresh()
    }

    func leave() {
        guard reading else { return }
        reading = false
        current = nil
        board.scale = savedScale
        board.bounds = board.frame.size == savedSize ? savedBounds : CGRect(x: savedBounds.minX, y: savedBounds.maxY - board.frame.height / savedScale,
                              width: board.frame.width / savedScale, height: board.frame.height / savedScale)
        board.needsDisplay = true
        if mapWindow.firstResponder === passage { mapWindow.makeFirstResponder(board) }
        refresh()
    }

    @objc func toggleSidebar() {
        if reading { leave() }
        documents.toggle()
        refresh()
        if let card = board.focused { board.reveal(card.frame) }
    }

    @objc private func arrange() {
        let frame = board.frame
        let width = min(260, floor(frame.width * (reading ? 0.29 : 0.36)))
        side.frame = CGRect(x: reading ? frame.maxX - width : frame.minX, y: frame.minY,
                            width: width, height: max(0, frame.height - (reading ? 0 : 70)))
        heading.frame = CGRect(x: 14, y: side.bounds.height - 38, width: width - 24, height: 24)
        list.frame = CGRect(x: 0, y: 1, width: width, height: max(0, side.bounds.height - 48))
        rows.frame.size.width = width
        guard reading else { return }
        page.frame = frame
        let available = frame.width - width
        path.frame = CGRect(x: 150, y: frame.height - 49, width: max(1, available - 162), height: 40)
        body.frame = CGRect(x: max(0, floor((available - 740) / 2)), y: 0,
                            width: min(740, available), height: max(1, frame.height - 56))
        passage.frame.size.width = body.contentSize.width
        fitPassage()
    }

    private func fitPassage() {
        guard let layout = passage.layoutManager, let container = passage.textContainer else { return }
        layout.ensureLayout(for: container)
        let height = ceil(layout.usedRect(for: container).maxY) + 2 * passage.textContainerInset.height
        passage.frame.size.height = max(body.contentSize.height, height)
    }

    var sidebarWidth:CGFloat { documents && !reading ? side.frame.width : 0 }
    func restyle() {
        mapWindow.effectiveAppearance.performAsCurrentDrawingAppearance {
            for panel in [page,side] { panel.layer?.backgroundColor = paper.cgColor }
            side.layer?.borderColor = rule.cgColor
        }
        source = ""
        refresh()
    }
    func refresh() {
        guard page.superview != nil else { return }
        if reading && board.focused == nil { leave(); return }
        readItem.title = reading ? "Back to Canvas" : "Reading Mode"
        sideItem.title = documents ? "Hide Document Sidebar" : "Show Document Sidebar"
        tools.isHidden = reading
        page.isHidden = !reading
        side.isHidden = !reading && !documents
        guard !side.isHidden else { return }
        arrange()
        let focused = board.focused
        heading.stringValue = reading ? "Branches" : "Documents"
        let cards = reading ? board.links.filter { $0.0 === focused }.map { $0.1 } : board.cards
        rows.subviews = []
        rows.frame.size.height = CGFloat(cards.count) * 34
        for (index, card) in cards.enumerated() {
            let button = destination(card)
            button.frame = CGRect(x: 10, y: CGFloat(index) * 34, width: rows.bounds.width - 20, height: 32)
            button.autoresizingMask = .width
            rows.addSubview(button)
            if card === focused { button.scrollToVisible(button.bounds) }
        }
        guard reading, let card = focused else { return }
        crumbs.subviews = []
        var x: CGFloat = 0
        var trail = board.trail(card)
        if trail.last !== card { trail.append(card) }
        for node in trail {
            let button = destination(node)
            button.sizeToFit()
            let width = min(180, button.frame.width + 12)
            button.frame = CGRect(x: x, y: 5, width: width, height: 30)
            crumbs.addSubview(button)
            x += width
            if node !== card {
                let slash = NSTextField(labelWithString: "/")
                slash.frame = CGRect(x: x, y: 11, width: 12, height: 18)
                crumbs.addSubview(slash)
                x += 12
            }
        }
        crumbs.frame.size = CGSize(width: x, height: 40)
        path.contentView.scroll(to: CGPoint(x: max(0, x - path.contentSize.width), y: 0))
        let changed = current !== card
        if changed || source != card.raw || passage.string != card.editor.string {
            current = nil
            source = card.raw
            let rendered = Markdown.render(source,factor:CGFloat(card.data["mindMapReadingSize"] as? Int ?? 100)/100)
            passage.textStorage?.setAttributedString(rendered.string == card.editor.string
                ? rendered : card.editor.attributedString())
            fitPassage()
            passage.setSelectedRange(card.editor.selectedRange())
            current = card
            if changed {
                passage.scrollRangeToVisible(passage.selectedRange())
                rows.scroll(.zero)
            }
        }
        if mapWindow.firstResponder !== composer.input { mapWindow.makeFirstResponder(passage) }
    }

    private func destination(_ card: Card) -> NSButton {
        let button = Destination(title: card.title.stringValue, target: self, action: #selector(go(_:)))
        button.card = card
        button.toolTip = button.title
        button.isBordered = false
        button.alignment = .left
        button.cell?.lineBreakMode = .byTruncatingTail
        button.contentTintColor = card === board.focused ? blue : ink
        return button
    }

    @objc private func go(_ button: Destination) {
        board.navigate(button.card)
    }

    @objc private func syncSelection() {
        guard let current, current.editor.string == passage.string else { return }
        current.editor.setSelectedRange(passage.selectedRange())
    }

    fileprivate func selectPassage() {
        syncSelection()
        guard let current, current.field == "text", current.generation == nil,
              passage.selectedRange().length > 0 else { return }
        current.showQuestion(focus: false)
        passage.scrollRangeToVisible(passage.selectedRange())
    }
}
