import AppKit

final class Reader: NSTextView {
    weak var owner: Card?
    override func keyDown(with event:NSEvent) {
        if !isEditable && composer.shortcut(event) { return }
        guard let card = owner, !hasMarkedText() else {
            super.keyDown(with:event)
            return
        }
        if event.keyCode == 53 {
            if !composer.isHidden { composer.cancel(); return }
            if card.editing && card.isText { card.toggle() }
            board.navigate(card)
        } else if !isEditable && event.keyCode == 48 {
            board.cycle(event.modifierFlags.contains(.shift) ? -1 : 1)
        } else if !isEditable && selectedRange().length == 0 &&
                  event.modifierFlags.intersection([.command,.control,.option,.shift]).isEmpty &&
                  [123,124,125,126,36].contains(event.keyCode) {
            board.keyDown(with:event)
        } else { super.keyDown(with:event) }
    }
    override func scrollToVisible(_ rect:NSRect) -> Bool {
        // AppKit scrolls a new text view to its insertion point, which moves text that nobody is editing.
        guard isEditable || selectedRange().length > 0 else { return false }
        return super.scrollToVisible(rect)
    }
    override func mouseDown(with event:NSEvent) {
        if let card = owner { board.focus(card,revealCard:false) }
        super.mouseDown(with:event)
        guard !isEditable, selectedRange().length > 0 else { return }
        owner?.offerQuestion()
    }
}

/// The real text and buttons of a card. A card has them only while someone uses it.
final class CardControls: NSView {
    let editor = Reader(usingTextLayoutManager:false)
    let port = NSButton()
    let edit = NSButton()
    let ask = NSButton()
    let expand = NSButton()
    let title = NSTextField(labelWithString:"")
    let scroll = CardScroll()
    let undo = UndoManager()

    init(_ card:Card) {
        super.init(frame:card.bounds)
        title.font = .systemFont(ofSize:13,weight:.semibold)
        title.textColor = ink
        title.lineBreakMode = .byTruncatingTail
        addSubview(title)
        icon(port,"circle.fill","Connect two cards")
        port.contentTintColor = blue
        port.image = port.image?.withSymbolConfiguration(.init(pointSize:8,weight:.medium))
        icon(expand,"arrow.up.left.and.arrow.down.right","Expand or restore card")
        for (button,action) in [(port,#selector(Card.connect)),(edit,#selector(Card.toggle)),(ask,#selector(Card.ask)),(expand,#selector(Card.enlarge))] {
            button.target = card
            button.action = action
            addSubview(button)
        }
        edit.isHidden = !card.isText
        ask.isHidden = !card.isText
        scroll.card = card
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.scrollerStyle = .overlay
        scroll.autohidesScrollers = true
        editor.owner = card
        editor.isVerticallyResizable = true
        editor.autoresizingMask = .width
        editor.textContainer?.widthTracksTextView = true
        editor.textContainerInset = CardLayout.inset
        editor.drawsBackground = false
        editor.delegate = card
        editor.allowsUndo = true
        editor.linkTextAttributes = CardDrawing.link
        scroll.documentView = editor
        scroll.contentView.postsBoundsChangedNotifications = true
        NotificationCenter.default.addObserver(card,selector:#selector(Card.scrolled),name:NSView.boundsDidChangeNotification,object:scroll.contentView)
        addSubview(scroll)
    }
    required init?(coder:NSCoder) { fatalError() }

    func arrange(_ layout:CardLayout) {
        frame = CGRect(origin:.zero,size:layout.size)
        port.frame = layout.port
        title.frame = layout.title
        expand.frame = layout.button("expand")
        edit.frame = layout.button("edit")
        ask.frame = layout.button("ask")
        scroll.frame = layout.text
        editor.minSize = NSSize(width:0,height:scroll.contentSize.height)
        editor.frame.size = scroll.contentSize
    }

    override func draw(_ dirtyRect:NSRect) {
        rule.setFill()
        CardLayout(size:bounds.size,group:false).line.fill()
    }
}

/// Shows a picture of itself that was drawn in the background. The controls replace the picture while the card is in use.
final class Card: NSView, NSTextViewDelegate {
    var data: Record
    let field: String
    private(set) var controls: CardControls?
    var lastViewed = Date()
    var draft = ""
    var generation: Task<Void,Never>?
    var quote = ""
    var editing = false
    var compactSize: CGSize?
    /// Passages of this card that other cards were asked about.
    var passages: [String] = []
    /// The selected text. It outlives the controls, and reading mode shares it.
    var selection = NSRange(location:0,length:0)

    var id: String { data["id"] as! String }
    var group: Bool { field == "label" }
    var isText: Bool { field == "text" }
    var raw: String { data[field] as? String ?? "" }
    var textSize: CGFloat { readingSize * CGFloat(data["mindMapReadingSize"] as? Int ?? 100)/100 }
    var shape: CardLayout { CardLayout(size:bounds.size,group:group) }
    /// The text as the card shows it. The background drawing has usually formatted it already.
    var formatted: NSAttributedString { drawnText ?? CardDrawing.text(raw,isMarkdown:isText && !editing,size:textSize) }
    /// False while the background is still formatting the text.
    var isFormatted: Bool { drawnText != nil || superview == nil }
    var name: String {
        guard isText else { return (data["type"] as! String).capitalized }
        let line = raw.split(separator:"\n",maxSplits:1).first.map(String.init) ?? ""
        return CardDrawing.title(editing ? line : Markdown.render(line,size:1).string)
    }

    init(_ node:Record) {
        data = node
        field = fields[node["type"] as! String]!
        let height = node["height"] as! Int
        super.init(frame:NSRect(x:Double(node["x"] as! Int),y:-Double(node["y"] as! Int)-Double(height),
                                width:Double(node["width"] as! Int),height:Double(height)))
        wantsLayer = true
        layerContentsRedrawPolicy = .never
        layer?.cornerRadius = 11
        layer?.borderWidth = 1
        layer?.shadowColor = NSColor.brown.cgColor
        layer?.shadowOpacity = 0.09
        layer?.shadowRadius = 10
        layer?.shadowOffset = CGSize(width:0,height:-3)
        layer?.masksToBounds = false
        picture.anchorPoint = .zero
        layer?.addSublayer(picture)
        editing = !isText
        updateSurface()
        arrange()
    }
    required init?(coder: NSCoder) { fatalError() }

    func updateSurface() {
        effectiveAppearance.performAsCurrentDrawingAppearance {
            layer?.backgroundColor = (group ? blue.withAlphaComponent(0.06) : paper).cgColor
            if layer?.borderWidth == 1 { layer?.borderColor = rule.cgColor }
        }
    }
    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        updateSurface()
        redraw()
    }

    func arrange() {
        // A group is translucent, so a full shadow would show through it.
        if !group { layer?.shadowPath = CGPath(roundedRect:bounds,cornerWidth:11,cornerHeight:11,transform:nil) }
        controls?.arrange(shape)
        controls?.editor.sizeToFit()
        redraw()
    }

    // MARK: Picture

    private let picture = CALayer()
    private var pictureScale: CGFloat = 0
    private var textHeight: CGFloat = 0
    private var passageHeights: [String:CGFloat]?
    private var textOffset: CGFloat = 0
    private var drawnText: NSAttributedString?
    private var isDrawing = false
    private var isOutdated = false

    /// Draws the card again because its content, size or colors changed.
    func redraw() {
        forgetPicture()
        passageHeights = nil
        drawIfNeeded()
    }

    private func forgetPicture() {
        pictureScale = 0
        drawnText = nil
        isOutdated = isDrawing
    }

    /// Draws the picture if the card is near the visible part of the canvas and has no picture for this zoom.
    /// `sharp` asks for the exact zoom. Without it, a stretched picture is good enough.
    func drawIfNeeded(sharp:Bool = false) {
        guard superview != nil, !(editing && isText && controls != nil) else { return }
        let scale = board.scale * (window?.backingScaleFactor ?? 2)
        guard pictureScale == 0 || (sharp && pictureScale != scale) else { return }
        draw(at:scale)
    }

    /// Finds where the passages are in a card that is itself too far away to need a picture.
    func findPassages() {
        guard passageHeights == nil, !passages.isEmpty, superview == nil else { return }
        draw(at:0)
    }

    private func draw(at scale:CGFloat) {
        guard !isDrawing else { isOutdated = true; return }
        isDrawing = true
        isOutdated = false
        pictureScale = scale
        let area = scale == 0 ? .zero : pixelAligned(scale)
        let drawing = CardDrawing(layout:shape,raw:raw,isMarkdown:isText && !editing,kind:data["type"] as! String,textSize:textSize,
                                  passages:passages,generating:generation != nil,offset:textOffset,area:area,pixelsPerPoint:scale,
                                  appearance:effectiveAppearance.bestMatch(from:[.darkAqua,.aqua]) ?? .aqua)
        Task.detached(priority:board.visibleRect.intersects(frame) ? .userInitiated : .utility) {
            let result = drawing.draw()
            await self.finish(result,area,scale)
        }
    }

    private func finish(_ result:CardDrawing.Picture,_ area:CGRect,_ scale:CGFloat) {
        isDrawing = false
        if !isOutdated {
            drawnText = result.text
            if library.reading && board.focused === self { library.refresh() }
        }
        textHeight = result.textHeight
        if passageHeights != result.passages {
            passageHeights = result.passages
            if !passages.isEmpty { backdrop.updateLinks(of:self) }
        }
        if superview != nil, let image = result.image {
            withoutAnimation {
                picture.frame = area
                picture.contents = image.surface
            }
        }
        if isOutdated {
            pictureScale = 0
            drawIfNeeded()
        } else { removeControlsIfUnused() }
    }

    /// The card's area, moved by less than a pixel so that the picture stays sharp.
    private func pixelAligned(_ scale:CGFloat) -> CGRect {
        let x = (frame.minX-board.bounds.minX)*scale, y = (frame.minY-board.bounds.minY)*scale
        return CGRect(x:(x.rounded()-x)/scale,y:(y.rounded()-y)/scale,
                      width:max(1,(bounds.width*scale).rounded())/scale,height:max(1,(bounds.height*scale).rounded())/scale)
    }

    /// Frees the picture of a card that is far away.
    func dropPicture() {
        pictureScale = 0
        withoutAnimation { picture.contents = nil }
    }

    /// Where a linked passage is on the canvas.
    func height(of passage:String) -> CGFloat? {
        guard !editing, let y = passageHeights?[passage] else { return nil }
        return frame.minY + shape.text.maxY - CardLayout.inset.height - y + textOffset
    }

    // MARK: Controls

    /// Replaces the picture with real text and buttons.
    @discardableResult func use() -> CardControls {
        if let controls { return controls }
        let new = CardControls(self), selected = selection, offset = textOffset
        controls = new
        new.arrange(shape)
        updateControls()
        isUpdating = true
        defer { isUpdating = false }
        addSubview(new)
        new.editor.setSelectedRange(selected)
        new.scroll.contentView.scroll(to:CGPoint(x:0,y:offset))
        selection = selected
        textOffset = offset
        withoutAnimation { picture.isHidden = true }
        return new
    }

    private var isUsed: Bool {
        guard let controls else { return false }
        if composer.owner === self || (isText && editing) { return true }
        if generation != nil { return false }
        return board.hovered === self || selection.length > 0 || (!isText && window?.firstResponder === controls.editor)
    }

    /// Goes back to the picture, once it is up to date.
    func removeControlsIfUnused() {
        guard let old = controls, !isUsed, !isDrawing else { return }
        if pictureScale == 0 { drawIfNeeded(); if isDrawing { return } }
        if window?.firstResponder === old.editor { window?.makeFirstResponder(board) }
        NotificationCenter.default.removeObserver(self,name:NSView.boundsDidChangeNotification,object:old.scroll.contentView)
        withoutAnimation { picture.isHidden = false }
        controls = nil
        old.removeFromSuperview()
    }

    private var isUpdating = false

    private func updateControls() {
        guard let controls else { return }
        isUpdating = true
        defer { isUpdating = false }
        let editor = controls.editor, position = controls.scroll.contentView.bounds.origin
        editor.isEditable = editing
        editor.isRichText = !editing
        if editing {
            editor.string = raw
            editor.font = isText ? .monospacedSystemFont(ofSize:14,weight:.regular) : .systemFont(ofSize:15)
            editor.textColor = ink
            editor.isAutomaticQuoteSubstitutionEnabled = false
            editor.isAutomaticDashSubstitutionEnabled = false
        } else {
            editor.textStorage?.setAttributedString(formatted)
            for passage in passages { mark(passage) }
        }
        editor.sizeToFit()
        controls.scroll.contentView.scroll(to:position)
        icon(controls.edit,editing ? "checkmark.circle.fill" : "pencil",editing ? "Read formatted Markdown" : "Edit Markdown")
        if editing { controls.edit.contentTintColor = blue }
        controls.edit.isEnabled = generation == nil
        icon(controls.ask,generation == nil ? "bubble.left" : "stop.circle.fill",generation == nil ? "Ask about this card" : "Stop generating")
        updateTitle()
    }

    func select(_ range:NSRange) {
        selection = range
        controls?.editor.setSelectedRange(range)
    }

    private func updateTitle() {
        guard let title = controls?.title else { return }
        let new = name
        if title.stringValue != new { title.stringValue = new; title.toolTip = new }
    }

    /// Shows the card's current content.
    func render() {
        updateControls()
        redraw()
    }

    func addPassage(_ passage:String) {
        guard !passage.isEmpty, !passages.contains(passage) else { return }
        passages.append(passage)
        mark(passage)
        redraw()
    }

    private func mark(_ passage:String) {
        guard !editing, let editor = controls?.editor else { return }
        let range = (editor.string as NSString).range(of:passage)
        if range.location != NSNotFound {
            editor.layoutManager?.addTemporaryAttribute(.backgroundColor,value:blue.withAlphaComponent(0.14),forCharacterRange:range)
        }
    }

    // MARK: Actions

    @objc func scrolled() {
        guard !isUpdating, let controls else { return }
        let offset = max(0,controls.scroll.contentView.bounds.minY)
        guard offset != textOffset else { return }
        textOffset = offset
        pictureScale = 0
        if !passages.isEmpty { backdrop.updateLinks(of:self) }
    }
    /// Scrolls the text without needing the controls.
    func scrollText(by distance:CGFloat) {
        let new = min(max(0,textHeight-shape.text.height),max(0,textOffset+distance))
        guard new != textOffset else { return }
        textOffset = new
        pictureScale = 0
        if let controls { controls.scroll.contentView.scroll(to:CGPoint(x:0,y:new)) } else { drawIfNeeded() }
        if !passages.isEmpty { backdrop.updateLinks(of:self) }
    }
    func pageDown() { scrollText(by:shape.text.height-30) }

    @objc func enlarge() {
        let size = compactSize ?? CGSize(width:max(560,frame.width),height:max(600,frame.height))
        compactSize = compactSize == nil ? frame.size : nil
        frame = CGRect(x:frame.minX,y:frame.maxY-size.height,width:size.width,height:size.height)
        data["width"] = Int(size.width)
        data["height"] = Int(size.height)
        arrange()
        backdrop.updateLinks(of:self)
        board.reveal(frame)
        board.changed()
    }
    @objc func toggle() {
        if composer.owner === self { composer.hide() }
        editing.toggle()
        selection = NSRange(location:0,length:0)
        forgetPicture()
        if editing {
            if controls == nil { use() } else { updateControls() }
            board.focus(self,revealCard:false)
            window?.makeFirstResponder(controls?.editor)
        } else {
            render()
            board.navigate(self)
        }
    }
    func offerQuestion() {
        guard generation == nil, !editing else { return }
        showQuestion(focus:false)
    }
    @objc func ask() { showQuestion(focus:true) }
    func showQuestion(focus:Bool) {
        if let generation { generation.cancel(); return }
        quote = raw == "New idea" || selection.length == 0 ? "" : ((controls?.editor.string ?? formatted.string) as NSString).substring(with:selection)
        composer.show(self,focus:focus)
    }
    func submit(preset:String? = nil) {
        guard composer.owner === self else { return }
        var question = preset ?? composer.input.string.trimmingCharacters(in:.whitespacesAndNewlines)
        if question.isEmpty && !quote.isEmpty { question = "Explain this passage" }
        guard !question.isEmpty else { return }
        composer.hide()
        if preset == nil { draft = "" }
        let source = raw == "New idea" ? "" : raw
        if source.isEmpty { data["text"] = question }
        if editing || source.isEmpty {
            editing = false
            render()
        }
        let child = board.branch(from:self,question:question,quote:quote)
        child.generate(question:question,source:source,quote:quote)
    }
    func generate(question:String,source:String,quote:String) {
        generation = Task {
            defer {
                generation = nil
                render()
                board.updateHover()
            }
            var body = ""
            var last = Date.distantPast
            do {
                try await Router.answer(question:question,source:source,selection:quote) { chunk in
                    body += chunk
                    if Date().timeIntervalSince(last) > 0.08 {
                        self.displayAnswer(question,body)
                        last = Date()
                    }
                }
                displayAnswer(question,body)
            } catch {
                displayAnswer(question,body + "\n\n" + (Task.isCancelled ? "Stopped." : error.localizedDescription))
            }
        }
        render()
    }
    func displayAnswer(_ question:String,_ body:String) {
        guard board.cards.contains(self) else { return }
        data["text"] = "# " + question + "\n\n" + body
        // The picture shows the answer as it grows, so the text is never laid out on the main thread.
        if controls != nil, isUsed { updateControls() }
        redraw()
        board.changed()
    }

    func textDidChange(_ notification: Notification) {
        guard editing, let editor = controls?.editor else { return }
        data[field] = editor.string
        forgetPicture()
        updateTitle()
        board.saveChanges()
        library.textChanged(self)
    }
    func textViewDidChangeSelection(_ notification: Notification) {
        guard !isUpdating, let editor = controls?.editor else { return }
        selection = editor.selectedRange()
        if selection.length == 0 { removeControlsIfUnused() }
    }
    func undoManager(for view:NSTextView) -> UndoManager? { controls?.undo }

    override func hitTest(_ point: NSPoint) -> NSView? {
        if group && point.y < frame.maxY-62 { return nil }
        return super.hitTest(point)
    }
    @objc func connect() { board.choose(self) }

    override func mouseDown(with event: NSEvent) {
        guard controls == nil else { board.navigate(self); return }
        let point = convert(event.locationInWindow,from:nil)
        if generation != nil {
            // While an answer arrives the card stays a picture, but its buttons work.
            if shape.button("ask").contains(point) { ask() }
            else if shape.button("expand").contains(point) { enlarge() }
            else { board.navigate(self) }
            return
        }
        board.hovered = self
        use()
        if let target = super.hitTest(superview!.convert(event.locationInWindow,from:nil)), target !== self, !(target is CardControls) {
            target.mouseDown(with:event)
        } else { board.navigate(self) }
    }
    override func mouseDragged(with event: NSEvent) {
        frame.origin.x += event.deltaX / board.scale
        frame.origin.y -= event.deltaY / board.scale
        data["x"] = Int(frame.minX.rounded())
        data["y"] = Int(-frame.maxY.rounded())
        backdrop.updateLinks(of:self)
        board.saveChanges()
    }
    override func scrollWheel(with event: NSEvent) {
        let overText = shape.text.contains(convert(event.locationInWindow,from:nil))
        if event.modifierFlags.contains(.command) || event.scrollingDeltaX != 0 || !overText { board.scrollWheel(with:event) }
        else if generation != nil { scrollText(by:-event.scrollingDeltaY) }
        else {
            board.hovered = self
            use().scroll.scrollWheel(with:event)
        }
    }

    // A picture says nothing to VoiceOver, so the card speaks for it.
    override func isAccessibilityElement() -> Bool { controls == nil }
    override func accessibilityRole() -> NSAccessibility.Role? { controls == nil ? .button : .group }
    override func accessibilityLabel() -> String? { name }
    override func accessibilityValue() -> Any? { controls == nil ? raw : nil }
    override func accessibilityPerformPress() -> Bool { use(); board.navigate(self); return true }
}
