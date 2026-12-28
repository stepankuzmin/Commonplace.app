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
            library?.leave()
            return
        }
        super.keyDown(with: event)
    }

}

private final class BranchDivider: NSView {
    var drag: ((CGFloat) -> Void)?
    private var offset:CGFloat = 0
    override func resetCursorRects() { addCursorRect(bounds,cursor:.columnResize) }
    override func mouseDown(with event:NSEvent) { offset = event.locationInWindow.x-frame.midX }
    override func mouseDragged(with event:NSEvent) { drag?(event.locationInWindow.x-offset) }
}

private final class Destination: NSButton {
    weak var card: Card?
}

@preconcurrency @MainActor final class Library: NSObject, NSTableViewDataSource, NSTableViewDelegate {
    private(set) var reading = false
    private var documents = false
    private let page = NSView()
    private let passage = Passage()
    private let stop = NSButton(title:"Stop",target:board,action:#selector(Board.question))
    private let origin = NSTextField(labelWithString:"")
    private let body = NSScrollView()
    private let path = NSScrollView()
    private let crumbs = NSView()
    private let side = NSView()
    private let divider = BranchDivider()
    private var branchWidth:CGFloat?
    var documentWidth:CGFloat { page.frame.width-side.frame.width }
    private let heading = NSTextField(labelWithString: "")
    private let count = NSTextField(labelWithString:"")
    private let contextLine = NSBox()
    private let back = NSButton()
    private let list = NSScrollView()
    private let rows = NSTableView()
    private var listed: [Card] = []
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
        host.addSubview(divider,positioned:.below,relativeTo:composer)
        divider.drag = { [weak self] x in
            self?.branchWidth = board.frame.maxX-x
            self?.arrange()
        }
        side.layer?.borderColor = rule.cgColor
        side.layer?.borderWidth = 1
        heading.font = .systemFont(ofSize: 14, weight: .semibold)
        count.alignment = .center
        count.textColor = stone
        count.font = .monospacedDigitSystemFont(ofSize:11,weight:.medium)
        count.wantsLayer = true
        count.layer?.cornerRadius = 9
        count.layer?.borderWidth = 1
        side.addSubview(count)
        side.addSubview(heading)
        side.addSubview(list)
        rows.addTableColumn(NSTableColumn())
        rows.headerView = nil
        rows.style = .plain
        rows.rowHeight = 34
        rows.intercellSpacing = .zero
        rows.backgroundColor = .clear
        rows.selectionHighlightStyle = .none
        rows.refusesFirstResponder = true
        rows.dataSource = self
        rows.delegate = self
        list.documentView = rows
        list.hasVerticalScroller = true
        for scroll in [body, list, path] {
            scroll.drawsBackground = false
            scroll.scrollerStyle = .overlay
            scroll.autohidesScrollers = true
        }
        back.setAccessibilityLabel("Back to canvas")
        back.target = self
        back.action = #selector(toggleReading)
        back.font = .systemFont(ofSize:12)
        back.wantsLayer = true
        back.layer?.cornerRadius = 10
        back.layer?.borderWidth = 1
        page.frame = board.frame
        page.addSubview(back)
        back.isBordered = false
        let restore = NSImageView()
        restore.image = NSImage(systemSymbolName:"arrow.down.right.and.arrow.up.left",accessibilityDescription:nil)
        restore.contentTintColor = stone
        restore.frame = CGRect(x:10,y:12,width:16,height:16)
        back.addSubview(restore)
        back.title = "Back to canvas"
        let backText = NSMutableParagraphStyle()
        backText.firstLineHeadIndent = 22
        backText.alignment = .center
        back.attributedTitle = NSAttributedString(string:back.title,attributes:[.foregroundColor:stone,.font:NSFont.systemFont(ofSize:12),.paragraphStyle:backText])
        back.contentTintColor = stone
        stop.isBordered = false
        stop.contentTintColor = blue
        page.addSubview(stop)
        contextLine.boxType = .separator
        page.addSubview(contextLine)
        origin.textColor = stone
        origin.font = .systemFont(ofSize:13)
        origin.lineBreakMode = .byTruncatingTail
        page.addSubview(origin)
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
        composer.hide()
        reading = false
        current = nil
        board.scale = savedScale
        board.bounds = board.frame.size == savedSize ? savedBounds : CGRect(x: savedBounds.minX, y: savedBounds.maxY - board.frame.height / savedScale,
                              width: board.frame.width / savedScale, height: board.frame.height / savedScale)
        board.moved()
        if mapWindow.firstResponder === passage || mapWindow.firstResponder === composer.input { mapWindow.makeFirstResponder(board) }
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
        let preferred = branchWidth ?? min(260,floor(frame.width*0.29))
        let width = reading ? min(max(150,preferred),frame.width-360) : min(260,floor(frame.width*0.36))
        side.frame = CGRect(x: reading ? frame.maxX - width : frame.minX, y: frame.minY,
                            width: width, height: max(0, frame.height - (reading ? 64 : 70)))
        heading.frame = CGRect(x: 14, y: side.bounds.height - 38, width: width - 70, height: 24)
        count.frame = CGRect(x:width-52,y:side.bounds.height-33,width:36,height:19)
        list.frame = CGRect(x: 0, y: 1, width: width, height: max(0, side.bounds.height - 48))
        rows.tableColumns[0].width = width
        guard reading else { return }
        page.frame = frame
        divider.frame = CGRect(x:side.frame.minX-5,y:frame.minY,width:10,height:side.frame.height)
        let available = frame.width - width
        back.frame = CGRect(x:frame.width-264,y:frame.height-52,width:134,height:40)
        stop.frame = CGRect(x:frame.width-358,y:frame.height-48,width:86,height:32)
        let left = max(0,floor((available-800)/2))+18
        path.frame = CGRect(x:left,y:frame.height-98,width:min(764,available-36),height:36)
        if composer.isHidden { layoutBody() } else { composer.resize() }
        contextLine.isHidden = origin.isHidden
        contextLine.frame = CGRect(x:left,y:frame.height-126,width:2,height:24)
        origin.frame = CGRect(x:left+12,y:frame.height-126,width:max(1,body.frame.width-48),height:22)
    }

    func layoutBody() {
        let available = documentWidth
        let bottom = composer.isHidden ? 0 : composer.frame.maxY+8
        body.frame = CGRect(x:max(0,floor((available-800)/2)),y:bottom,width:min(800,available),
                            height:max(1,page.bounds.height-bottom-(origin.isHidden ? 98 : 130)))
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
            back.layer?.backgroundColor = barColor.cgColor
            back.layer?.borderColor = rule.cgColor
            count.layer?.borderColor = rule.cgColor
            page.layer?.backgroundColor = canvasColor.cgColor
            side.layer?.backgroundColor = barColor.cgColor
            side.layer?.borderColor = rule.cgColor
        }
        source = ""
        refresh()
    }
    func textChanged(_ card: Card) {
        if reading { refresh(); return }
        guard documents, let row = listed.firstIndex(of: card),
              let cell = rows.view(atColumn: 0, row: row, makeIfNecessary: false),
              let button = cell.subviews.first as? Destination else { return }
        let title = card.name
        if button.title != title {
            button.title = title
            button.toolTip = title
        }
    }

    func refresh() {
        guard page.superview != nil else { return }
        if reading && board.focused == nil { leave(); return }
        readItem.title = reading ? "Back to Canvas" : "Reading Mode"
        sideItem.title = documents ? "Hide Document Sidebar" : "Show Document Sidebar"
        toolbar.isHidden = reading
        divider.isHidden = !reading
        page.isHidden = !reading
        side.isHidden = !reading && !documents
        guard !side.isHidden else { return }
        let focused = board.focused
        if reading, let card = focused {
            if card.isText && composer.owner !== card {
                card.quote = ""
                composer.present(card)
            }
            stop.isHidden = card.generation == nil
            let quote = board.links.firstIndex { $0.1 === card }.flatMap { board.edges[$0]["mindMapSelection"] as? String }
            let question = card.data["mindMapQuestion"] as? String
            origin.stringValue = [quote.map { "“" + $0 + "”" },question].compactMap { $0 }.joined(separator:" — ")
            origin.toolTip = origin.stringValue
            origin.isHidden = origin.stringValue.isEmpty
        }
        arrange()
        listed = reading ? board.links.filter { $0.0 === focused }.map { $0.1 } : board.cards
        heading.stringValue = reading ? "Branches" : "Documents"
        count.stringValue = String(listed.count)
        rows.rowHeight = reading ? 66 : 34
        rows.reloadData()
        if let index = listed.firstIndex(where: { $0 === focused }) { rows.scrollRowToVisible(index) }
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
                let slash = NSTextField(labelWithString: "›")
                slash.frame = CGRect(x: x, y: 11, width: 12, height: 18)
                crumbs.addSubview(slash)
                x += 12
            }
        }
        crumbs.frame.size = CGSize(width: x, height: 36)
        path.contentView.scroll(to: CGPoint(x: max(0, x - path.contentSize.width), y: 0))
        let changed = current !== card
        if changed || (source != card.shown && card.isFormatted) {
            current = nil
            source = card.shown
            passage.textStorage?.setAttributedString(card.formatted)
            fitPassage()
            passage.setSelectedRange(card.selection)
            current = card
            if changed {
                passage.scrollRangeToVisible(passage.selectedRange())
                if !listed.isEmpty { rows.scrollRowToVisible(0) }
            }
        }
        if mapWindow.firstResponder !== composer.input { mapWindow.makeFirstResponder(passage) }
    }

    func numberOfRows(in tableView: NSTableView) -> Int { listed.count }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        let cell = NSView(frame: CGRect(x: 0, y: 0, width: rows.bounds.width, height: rows.rowHeight))
        let button = destination(listed[row])
        button.frame = CGRect(x: 10, y: 3, width: cell.bounds.width - 20, height: rows.rowHeight-6)
        if reading {
            button.wantsLayer = true
            button.layer?.cornerRadius = 10
            button.layer?.borderWidth = 1
            button.layer?.borderColor = rule.cgColor
            button.layer?.backgroundColor = paper.cgColor
            let node = listed[row]
            let label = (node.data["mindMapQuestion"] as? String) ?? node.name
            let quote = board.links.firstIndex { $0.0 === board.focused && $0.1 === node }.flatMap { board.edges[$0]["mindMapSelection"] as? String }
            let paragraph = NSMutableParagraphStyle()
            paragraph.firstLineHeadIndent = 12
            paragraph.headIndent = 12
            paragraph.lineBreakMode = .byTruncatingTail
            let title = NSMutableAttributedString(string:label,attributes:[.font:NSFont.systemFont(ofSize:12,weight:.semibold),.foregroundColor:blue,.paragraphStyle:paragraph])
            title.append(NSAttributedString(string:"\n" + (quote.map { "“" + $0 + "”" } ?? "Open"),attributes:[.font:NSFont.systemFont(ofSize:12),.foregroundColor:stone,.paragraphStyle:paragraph]))
            button.cell?.usesSingleLineMode = false
            button.attributedTitle = title
        }
        button.autoresizingMask = .width
        cell.addSubview(button)
        return cell
    }

    private func destination(_ card: Card) -> NSButton {
        let button = Destination(title: card.name, target: self, action: #selector(go(_:)))
        button.card = card
        button.toolTip = button.title
        button.isBordered = false
        button.font = .systemFont(ofSize:12,weight:card === board.focused ? .semibold : .regular)
        button.alignment = .left
        button.cell?.lineBreakMode = .byTruncatingTail
        button.contentTintColor = card === board.focused ? ink : stone
        return button
    }

    @objc private func go(_ button: Destination) {
        board.navigate(button.card)
    }

    @objc private func syncSelection() {
        current?.select(passage.selectedRange())
    }

    fileprivate func selectPassage() {
        syncSelection()
        guard let current, current.field == "text", current.generation == nil else { return }
        current.showQuestion(focus: false)
        passage.scrollRangeToVisible(passage.selectedRange())
    }
}
