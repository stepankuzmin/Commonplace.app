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
        owner?.showLiveText()
        if let card = owner { board.focus(card,revealCard:false) }
        super.mouseDown(with:event)
        guard !isEditable, selectedRange().length > 0 else { return }
        owner?.offerQuestion()
    }
}

/// The title of a card with controls. A text field would lay out the whole header, buttons included, each time the title changes while typing.
final class TitleLabel: NSView {
    var stringValue = "" { didSet { if stringValue != oldValue { needsDisplay = true } } }
    override func draw(_ dirtyRect:NSRect) { CardDrawing.drawTitle(stringValue,in:bounds) }
    override func isAccessibilityElement() -> Bool { true }
    override func accessibilityRole() -> NSAccessibility.Role? { .staticText }
    override func accessibilityValue() -> Any? { stringValue }
}

/// A header button of a card with controls. Each NSButton lays out and renders its symbol again whenever a card gets controls,
/// which made showing them take several milliseconds.
final class CardButton: NSView {
    weak var target: AnyObject?
    var action: Selector?
    private var symbol = "", shape = NSImage.SymbolConfiguration(scale:.medium), tint = stone
    var isEnabled = true { didSet { needsDisplay = true } }
    private var isPressed = false { didSet { needsDisplay = true } }

    func show(_ symbol:String,_ tip:String,tint:NSColor = stone,shape:NSImage.SymbolConfiguration = .init(scale:.medium)) {
        guard symbol != self.symbol || tint != self.tint || tip != toolTip || shape != self.shape else { return }
        (self.symbol,self.tint,self.shape) = (symbol,tint,shape)
        toolTip = tip
        needsDisplay = true
    }

    // Cache the small set of header icons. Draw directly at high zoom to keep edges sharp.
    private struct Icon: Hashable {
        let symbol: String
        let tint: NSColor
        let shape: NSImage.SymbolConfiguration
        let appearance: NSAppearance.Name
    }
    private static var icons: [Icon:NSImage] = [:]

    override func draw(_ dirtyRect:NSRect) {
        let opacity: CGFloat = isEnabled && !isPressed ? 1 : 0.4
        if board.scale > 1 {
            CardDrawing.drawSymbol(symbol,in:bounds,tint.withAlphaComponent(opacity),shape)
            return
        }
        let key = Icon(symbol:symbol,tint:tint,shape:shape,appearance:effectiveAppearance.name)
        if Self.icons[key] == nil {
            let image = NSImage(size:bounds.size)
            image.lockFocus()
            CardDrawing.drawSymbol(symbol,in:bounds,tint,shape)
            image.unlockFocus()
            Self.icons[key] = image
        }
        Self.icons[key]?.draw(in:bounds,from:.zero,operation:.sourceOver,fraction:opacity)
    }

    override func mouseDown(with event:NSEvent) {
        guard isEnabled else { return }
        let highlight = CALayer()
        if let card = target as? Card, superview?.layer?.opacity == 0 {
            highlight.frame = convert(bounds.insetBy(dx:2,dy:3),to:card)
            highlight.cornerRadius = 6
            highlight.backgroundColor = stone.withAlphaComponent(0.18).cgColor
            withoutAnimation { card.layer?.addSublayer(highlight) }
        }
        defer { withoutAnimation { highlight.removeFromSuperlayer() } }
        isPressed = true
        window?.trackEvents(matching:[.leftMouseDragged,.leftMouseUp],timeout:.infinity,mode:.eventTracking) { [weak self] event,stop in
            guard let self, let event else { return }
            let inside = bounds.contains(convert(event.locationInWindow,from:nil))
            highlight.isHidden = !inside
            isPressed = inside && event.type == .leftMouseDragged
            if event.type == .leftMouseUp {
                stop.pointee = true
                if inside { press() }
            }
        }
    }

    private func press() { NSApp.sendAction(action!,to:target,from:self) }

    override func isAccessibilityElement() -> Bool { true }
    override func accessibilityRole() -> NSAccessibility.Role? { .button }
    override func accessibilityLabel() -> String? { toolTip }
    override func isAccessibilityEnabled() -> Bool { isEnabled }
    override func accessibilityPerformPress() -> Bool { guard isEnabled else { return false }; press(); return true }
}

/// The real text and buttons of a card. A card has them only while someone uses it.
final class CardControls: NSView {
    let editor = Reader(usingTextLayoutManager:false)
    let port = CardButton()
    let edit = CardButton()
    let ask = CardButton()
    let expand = CardButton()
    let retry = CardButton()
    let title = TitleLabel()
    let scroll = CardScroll()
    let undo = UndoManager()

    init(_ card:Card) {
        super.init(frame:card.bounds)
        wantsLayer = true
        addSubview(title)
        port.show("circle.fill","Connect two cards",tint:blue,shape:.init(pointSize:8,weight:.medium))
        expand.show("arrow.up.left.and.arrow.down.right","Expand or restore card")
        retry.show("arrow.clockwise","Try again",tint:blue)
        for (button,action) in [(port,#selector(Card.connect)),(edit,#selector(Card.toggle)),(ask,#selector(Card.ask)),(expand,#selector(Card.enlarge)),(retry,#selector(Card.retry))] {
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
        retry.frame = layout.button("retry")
        retry.isHidden = !layout.retry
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
    /// Why the last answer stopped. The file keeps only the mark that the answer is unfinished.
    private var failure: String?
    var canRetry: Bool { data["mindMapUnfinished"] != nil && generation == nil && !editing }
    var quote = ""
    var editing = false
    /// Passages of this card that other cards were asked about.
    var passages: [String] = []
    /// The selected text. It outlives the controls, and reading mode shares it.
    var selection = NSRange(location:0,length:0)

    var id: String { data["id"] as! String }
    var group: Bool { field == "label" }
    var isText: Bool { field == "text" }
    var raw: String { data[field] as? String ?? "" }
    /// The text to read. An unfinished answer ends with the reason, which is not part of the card's text.
    var shown: String {
        guard canRetry else { return raw }
        return raw + "\n\n> " + (failure ?? "The answer was interrupted.").replacingOccurrences(of:"\n",with:" ")
    }
    var textSize: CGFloat { readingSize * CGFloat(data["mindMapReadingSize"] as? Int ?? 100)/100 }
    var shape: CardLayout { CardLayout(size:bounds.size,group:group,retry:canRetry) }
    /// The text as the card shows it. The background drawing has usually formatted it already.
    var formatted: NSAttributedString {
        preparedText ?? CardDrawing.text(shown,isMarkdown:isText && !editing,size:textSize)
    }
    private var preparedText: NSAttributedString? {
        if let drawnText { return drawnText }
        guard !editing, let draft = formattedDraft, draft.raw == shown, draft.size == textSize else { return nil }
        return draft.text
    }
    /// The Markdown being edited, formatted in the background, so leaving the editor does not format it on the main thread.
    private var formattedDraft: (raw:String,size:CGFloat,text:NSAttributedString)?
    private var isFormattingDraft = false

    private func formatDraft() {
        guard isText, editing, !isFormattingDraft, formattedDraft?.raw != raw || formattedDraft?.size != textSize else { return }
        isFormattingDraft = true
        let raw = raw, size = textSize
        Task.detached(priority:.utility) {
            let text = CardDrawing.Formatted(text:CardDrawing.text(raw,isMarkdown:true,size:size))
            await self.finishDraft(raw,size,text)
        }
    }

    private func finishDraft(_ raw:String,_ size:CGFloat,_ formatted:CardDrawing.Formatted) {
        isFormattingDraft = false
        guard editing else { return }
        formattedDraft = (raw,size,formatted.text)
        formatDraft()
    }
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
        showLiveText()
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
        // Zoom and scrolling change the pixels, but keep the same formatted document.
        let prepared = preparedText.map { CardDrawing.Formatted(text:$0) }
        let drawing = CardDrawing(layout:shape,raw:shown,prepared:prepared,isMarkdown:isText && !editing,kind:data["type"] as! String,textSize:textSize,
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
        // Keep the exact same pixels while hovering. The controls still receive input.
        withoutAnimation {
            picture.isHidden = editing || selected.length > 0 || picture.contents == nil || pictureScale == 0
            new.layer?.opacity = picture.isHidden ? 1 : 0
        }
        return new
    }

    fileprivate func showLiveText() {
        guard let controls, !picture.isHidden else { return }
        withoutAnimation {
            picture.isHidden = true
            controls.layer?.opacity = 1
        }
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
        if controls.superview != nil { showLiveText() }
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
        controls.edit.show(editing ? "checkmark.circle.fill" : "pencil",editing ? "Read formatted Markdown" : "Edit Markdown",tint:editing ? blue : stone)
        controls.edit.isEnabled = generation == nil
        controls.title.frame = shape.title
        controls.retry.isHidden = !canRetry
        controls.ask.show(generation == nil ? "bubble.left" : "stop.circle.fill",generation == nil ? "Ask about this card" : "Stop generating")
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
        redraw()
        updateControls()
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
        // AppKit aligns a newly attached text view to the pixel grid, even without input.
        let pixels = board.scale * (window?.backingScaleFactor ?? 2)
        guard abs(offset-textOffset)*pixels >= 0.5 else { return }
        showLiveText()
        textOffset = offset
        pictureScale = 0
        if !passages.isEmpty { backdrop.updateLinks(of:self) }
    }
    /// Scrolls the text without needing the controls.
    func scrollText(by distance:CGFloat) {
        let new = min(max(0,textHeight-shape.text.height),max(0,textOffset+distance))
        guard new != textOffset else { return }
        showLiveText()
        textOffset = new
        pictureScale = 0
        if let controls { controls.scroll.contentView.scroll(to:CGPoint(x:0,y:new)) } else { drawIfNeeded() }
        if !passages.isEmpty { backdrop.updateLinks(of:self) }
    }
    /// Whether some text is outside the visible part.
    var hasMoreText: Bool {
        guard let controls, generation == nil else { return textHeight > shape.text.height + 1 }
        return controls.editor.frame.height > controls.scroll.contentSize.height + 1
    }
    /// Scrolls the text with a gesture that belongs to this card.
    func scrollText(with event:NSEvent,isNew:Bool) {
        // During momentum the pointer can leave the card, which replaces its controls with the picture.
        guard generation == nil, isNew || controls != nil else { scrollText(by:-event.scrollingDeltaY); return }
        if isNew { board.hovered = self }
        use().scroll.scrollText(with:event)
    }
    func pageDown() { scrollText(by:shape.text.height-30) }

    @objc func enlarge() {
        let size: CGSize
        if let saved = data["mindMapCompactSize"] as? [Int], saved.count == 2, saved.allSatisfy({ $0 > 0 }) {
            size = CGSize(width:saved[0],height:saved[1])
            data.removeValue(forKey:"mindMapCompactSize")
        } else if frame.size == CGSize(width:560,height:600) {
            // Older canvases saved expanded cards without the original dimensions.
            if group { size = CGSize(width:500,height:320) }
            else if !isText { size = CGSize(width:248,height:100) }
            else if data["mindMapQuestion"] != nil { size = CGSize(width:410,height:440) }
            else { size = CGSize(width:420,height:460) }
        } else {
            data["mindMapCompactSize"] = [Int(frame.width),Int(frame.height)]
            size = frame.width >= 560 && frame.height >= 600
                ? CGSize(width:frame.width+140,height:frame.height+140)
                : CGSize(width:max(560,frame.width),height:max(600,frame.height))
        }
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
            formatDraft()
            board.focus(self,revealCard:false)
            window?.makeFirstResponder(controls?.editor)
        } else {
            render()
            formattedDraft = nil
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
    @objc func retry() {
        guard canRetry, let question = data["mindMapQuestion"] as? String else { return }
        let link = board.links.firstIndex { $0.1 === self }
        generate(question:question,source:link.map { board.links[$0].0.raw } ?? "",
                 quote:link.flatMap { board.edges[$0]["mindMapSelection"] as? String } ?? "")
    }
    func generate(question:String,source:String,quote:String) {
        failure = nil
        data["mindMapUnfinished"] = true
        board.changed()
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
                data.removeValue(forKey:"mindMapUnfinished")
                displayAnswer(question,body)
            } catch {
                failure = Task.isCancelled ? "Stopped." : error.localizedDescription
                if !body.isEmpty { displayAnswer(question,body) }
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
        data.removeValue(forKey:"mindMapUnfinished")
        forgetPicture()
        formatDraft()
        updateTitle()
        board.saveChanges()
        library.textChanged(self)
    }
    func textViewDidChangeSelection(_ notification: Notification) {
        guard !isUpdating, let editor = controls?.editor else { return }
        selection = editor.selectedRange()
        if selection.length > 0 { showLiveText() }
        if selection.length == 0 { removeControlsIfUnused() }
    }
    func undoManager(for view:NSTextView) -> UndoManager? { controls?.undo }

    override func hitTest(_ point: NSPoint) -> NSView? {
        if group && point.y < frame.maxY-62 { return nil }
        return super.hitTest(point)
    }
    @objc func connect() { board.choose(self) }

    /// The cards that move with this one during a drag: for a group, those fully inside it when the drag starts.
    private var carried: [Card] = []

    override func mouseDown(with event: NSEvent) {
        carried = group ? board.cards.filter { $0 !== self && frame.contains($0.frame) } : []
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
        for card in [self] + carried {
            card.frame.origin.x += event.deltaX / board.scale
            card.frame.origin.y -= event.deltaY / board.scale
            card.data["x"] = Int(card.frame.minX.rounded())
            card.data["y"] = Int(-card.frame.maxY.rounded())
            backdrop.updateLinks(of:card)
        }
        if !carried.isEmpty { board.showNearbyCards() }
        board.saveChanges()
    }
    override func scrollWheel(with event: NSEvent) {
        let overText = shape.text.contains(convert(event.locationInWindow,from:nil))
        board.scroll(event,over:overText ? self : nil)
    }

    // A picture says nothing to VoiceOver, so the card speaks for it.
    override func isAccessibilityElement() -> Bool { controls == nil }
    override func accessibilityRole() -> NSAccessibility.Role? { controls == nil ? .button : .group }
    override func accessibilityLabel() -> String? { name }
    override func accessibilityValue() -> Any? { controls == nil ? shown : nil }
    override func accessibilityPerformPress() -> Bool { use(); board.navigate(self); return true }
}
