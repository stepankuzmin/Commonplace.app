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
                  [123,124,125,126,36,51,117].contains(event.keyCode) {
            board.keyDown(with:event)
        } else { super.keyDown(with:event) }
    }
    // A card that is only being read has no text to delete, so Edit > Delete means the card.
    override func delete(_ sender:Any?) {
        if isEditable { super.delete(sender) } else if selectedRange().length == 0 { board.delete(sender) }
    }
    override func validateUserInterfaceItem(_ item:any NSValidatedUserInterfaceItem) -> Bool {
        if !isEditable && item.action == #selector(delete(_:)) { return selectedRange().length == 0 }
        return super.validateUserInterfaceItem(item)
    }
    override func scrollToVisible(_ rect:NSRect) -> Bool {
        // AppKit scrolls a new text view to its insertion point, which moves text that nobody is editing.
        guard isEditable && window?.firstResponder === self || selectedRange().length > 0 else { return false }
        return super.scrollToVisible(rect)
    }
    override func setFrameSize(_ size:NSSize) {
        // AppKit flashes the scroll bar when the height of the text changes. Only scrolling may show it.
        if size != frame.size { enclosingScrollView?.verticalScroller?.alphaValue = 0 }
        super.setFrameSize(size)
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

    override func rightMouseDown(with event:NSEvent) {
        if action == #selector(Card.toggleCollapse), let card = target as? Card { card.toggleBranch() }
        else { super.rightMouseDown(with:event) }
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
    let more = CardButton()
    let collapse = CardButton()
    let expand = CardButton()
    let title = TitleLabel()
    let scroll = CardScroll()
    let undo = TypingHistory()

    init(_ card:Card) {
        super.init(frame:card.bounds)
        wantsLayer = true
        addSubview(title)
        more.show("more","Card menu")
        expand.show("arrow.up.left.and.down.right.and.arrow.up.right.and.down.left","Open document with branches")
        for (button,action) in [(more,#selector(Card.showMenu)),(collapse,#selector(Card.toggleCollapse)),(expand,#selector(Card.openDocument))] {
            button.target = card
            button.action = action
            addSubview(button)
        }
        scroll.card = card
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.verticalScroller?.alphaValue = 0
        scroll.scrollerStyle = .overlay
        scroll.autohidesScrollers = true
        editor.owner = card
        editor.isVerticallyResizable = true
        editor.autoresizingMask = .width
        editor.textContainer?.widthTracksTextView = false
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
        more.frame = layout.button("more")
        needsDisplay = true
        title.frame = layout.title
        collapse.frame = layout.button("collapse")
        collapse.show(layout.collapsed ? "plus" : "minus",
                      (layout.collapsed ? "Expand card" : "Collapse card") + " · Right-click toggles branch")
        scroll.isHidden = layout.collapsed
        expand.frame = layout.button("expand")
        // Between pixels, AppKit would move the text to the nearest one, away from its place in the picture.
        scroll.frame = scroll.card!.backingAlignedRect(layout.text,options:.alignAllEdgesOutward)
        editor.textContainer?.size = layout.textContainer
        editor.minSize = NSSize(width:0,height:scroll.contentSize.height)
        editor.frame.size = scroll.contentSize
    }

    /// Puts the text where the picture has it. AppKit moves a new text view by a fraction of a pixel, so that is undone too.
    func scrollText(to offset:CGFloat) {
        let clip = scroll.contentView
        editor.setFrameOrigin(.zero)
        clip.scroll(to:clip.constrainBoundsRect(CGRect(x:0,y:offset,width:clip.bounds.width,height:clip.bounds.height)).origin)
    }

    override func draw(_ dirtyRect:NSRect) {
        if let card = scroll.card { CardDrawing.headerBackground(card.shape) }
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
    /// Counts answers, so one that was stopped cannot change the card later.
    private var attempt = 0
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
    var shape: CardLayout { CardLayout(size:bounds.size,group:group,collapsed:collapsed) }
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
        super.init(frame:Self.frame(node))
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
        let corner = CGMutablePath()
        corner.move(to:.zero)
        corner.addLine(to:CGPoint(x:17,y:17))
        corner.addArc(tangent1End:CGPoint(x:17,y:0),tangent2End:.zero,radius:10)
        corner.closeSubpath()
        grip.path = corner
        grip.zPosition = 1
        layer?.addSublayer(grip)
        editing = !isText
        updateSurface()
        arrange()
    }
    required init?(coder: NSCoder) { fatalError() }
    private static func frame(_ node:Record) -> CGRect {
        let height = node["mindMapCollapsed"] as? Bool == true ? 38 : (node["height"] as! Int)
        return CGRect(x:node["x"] as! Int,y:-(node["y"] as! Int)-height,width:node["width"] as! Int,height:height)
    }

    func updateSurface() {
        effectiveAppearance.performAsCurrentDrawingAppearance {
            grip.fillColor = stone.withAlphaComponent(0.5).cgColor
            layer?.backgroundColor = (group ? blue.withAlphaComponent(0.06) : paper).cgColor
            if layer?.borderWidth == 1 { layer?.borderColor = rule.cgColor }
            else if layer?.borderWidth == 1.25 { layer?.borderColor = focusColor.cgColor }
        }
    }
    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        updateSurface()
        redraw()
    }

    private let grip = CAShapeLayer()
    private var resizeStart: (point:CGPoint,size:CGSize)?
    private var cornerRect:CGRect { CGRect(x:bounds.width-20,y:0,width:20,height:20) }

    override func resetCursorRects() {
        super.resetCursorRects()
        if !collapsed { addCursorRect(cornerRect,cursor:.frameResize(position:.bottomRight,directions:.all)) }
    }

    func arrange() {
        withoutAnimation {
            grip.isHidden = collapsed
            grip.frame = CGRect(x:bounds.width-18,y:1,width:17,height:17)
        }
        // A group is translucent, so a full shadow would show through it.
        if !group { layer?.shadowPath = CGPath(roundedRect:bounds,cornerWidth:11,cornerHeight:11,transform:nil) }
        showLiveText()
        if let controls {
            // A new layout scrolls to the top, so go back to the text that was visible.
            let offset = textOffset
            isUpdating = true
            controls.arrange(shape)
            controls.editor.sizeToFit()
            controls.scrollText(to:offset)
            isUpdating = false
            textOffset = max(0,controls.scroll.contentView.bounds.minY)
        }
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
                                  passages:passages,offset:textOffset,area:area,pixelsPerPoint:scale,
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
        if superview != nil, let image = result.image, !isOutdated || !collapsed {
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
        guard !collapsed, !editing, let y = passageHeights?[passage] else { return nil }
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
        new.scrollText(to:offset)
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
        let editor = controls.editor, offset = textOffset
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
        controls.scrollText(to:offset)
        controls.title.frame = shape.title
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

    func show(passages new:[String]) {
        guard passages != new else { return }
        passages = new
        if !editing, let editor = controls?.editor {
            editor.layoutManager?.removeTemporaryAttribute(.backgroundColor,forCharacterRange:NSRange(location:0,length:(editor.string as NSString).length))
            passages.forEach(mark)
        }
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
        if collapsed { return false }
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
    func pageDown() { if !collapsed { scrollText(by:shape.text.height-30) } }

    var collapsed:Bool { data["mindMapCollapsed"] as? Bool == true }

    @objc func openDocument() {
        composer.hide()
        board.focus(self,revealCard:false)
        library.toggleReading()
    }

    @objc func toggleCollapse() { setCollapsed(!collapsed, cards:[self]) }

    @objc func toggleBranch() {
        let children = Dictionary(grouping:board.links,by:{ $0.0.id })
        var branch = [Card](), pending = [self], seen = Set<String>()
        while let card = pending.popLast() {
            guard seen.insert(card.id).inserted else { continue }
            branch.append(card)
            for link in children[card.id] ?? [] { pending.append(link.1) }
        }
        setCollapsed(branch.contains { !$0.collapsed }, cards:branch)
    }

    private func setCollapsed(_ value:Bool, cards:[Card]) {
        history.record()
        for card in cards where card.collapsed != value {
            if value {
                if composer.owner === card { composer.hide() }
                if card.isText && card.editing { card.toggle() }
                if card.window?.firstResponder === card.controls?.editor { card.window?.makeFirstResponder(board) }
            }
            card.data["mindMapCollapsed"] = value ? true : nil
            let height = Self.frame(card.data).height
            card.frame = CGRect(x:card.frame.minX,y:card.frame.maxY-height,width:card.frame.width,height:height)
            if value { card.dropPicture() }
            card.arrange()
        }
        backdrop.updateLinks(of:cards.count == 1 ? self : nil)
        board.changed()
    }

    @objc func toggle() {
        if collapsed && !editing { toggleCollapse() }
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
            endTyping()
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
        guard generation == nil, composer.owner === self else { return }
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
        attempt += 1
        let this = attempt
        generation = Task {
            var body = ""
            var last = Date.distantPast
            var problem: String?
            do {
                try await Router.answer(question:question,source:source,selection:quote) { chunk in
                    body += chunk
                    if this == attempt, Date().timeIntervalSince(last) > 0.08 {
                        self.displayAnswer(question,body)
                        last = Date()
                    }
                }
            } catch { problem = Task.isCancelled ? "Stopped." : error.localizedDescription }
            guard this == attempt else { return }
            failure = problem
            if problem == nil { data.removeValue(forKey:"mindMapUnfinished") }
            if problem == nil || !body.isEmpty { displayAnswer(question,body) }
            generation = nil
            render()
            board.updateHover()
            history.recordSoon()
        }
        render()
    }
    /// Stops the answer at once. What still arrives is ignored.
    func stop() {
        attempt += 1
        generation?.cancel()
        generation = nil
    }
    private func displayAnswer(_ question:String,_ body:String) {
        data["text"] = "# " + question + "\n\n" + body
        // The picture shows the answer as it grows, so the text is never laid out on the main thread.
        if controls != nil, isUsed { updateControls() }
        redraw()
        board.saveChanges()
        library.refresh()
    }
    /// Shows the card as it was, or will be again, at another point in the history.
    func show(_ node:Record) {
        stop()
        failure = nil
        data = node
        if isText { editing = false }
        selection = NSRange(location:0,length:0)
        controls?.undo.removeAllActions()
        frame = Self.frame(node)
        arrange()
        updateControls()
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
    func textDidEndEditing(_ notification: Notification) { endTyping() }
    /// From here on the whole edit is one step in the history.
    private func endTyping() {
        controls?.undo.removeAllActions()
        history.recordSoon()
    }
    func textViewDidChangeSelection(_ notification: Notification) {
        guard !isUpdating, let editor = controls?.editor else { return }
        selection = editor.selectedRange()
        if selection.length > 0 { showLiveText() }
        if selection.length == 0 { removeControlsIfUnused() }
    }
    func undoManager(for view:NSTextView) -> UndoManager? { editing ? controls?.undo : history }

    override func hitTest(_ point: NSPoint) -> NSView? {
        guard !isHidden, frame.contains(point) else { return nil }
        if !collapsed && cornerRect.contains(convert(point,from:superview)) { return self }
        if group && point.y < frame.maxY-62 { return nil }
        let target = super.hitTest(point)
        if point.y >= frame.maxY-38 && !(target is CardButton) { return self }
        return target
    }
    @objc func connect() { board.choose(self) }

    func cardMenu() -> NSMenu {
        let menu = NSMenu(title:"Card menu")
        func add(_ title:String,_ icon:String,_ action:Selector,_ target:AnyObject) {
            let item = menu.addItem(withTitle:title,action:action,keyEquivalent:"")
            item.target = target
            item.image = NSImage(systemSymbolName:icon,accessibilityDescription:nil)
        }
        if isText {
            add(generation == nil ? "Ask…" : "Stop generating",generation == nil ? "bubble.left" : "stop.circle",#selector(ask),self)
            if canRetry { add("Try again","arrow.clockwise",#selector(retry),self) }
            if generation == nil { add(editing ? "Done editing" : "Edit Markdown",editing ? "checkmark" : "pencil",#selector(toggle),self) }
            add("Copy as Markdown","doc.on.doc",#selector(Transfer.copyDocument),transfer)
            if !editing {
                let sizes = NSMenu(title:"Text size")
                for (title,tag) in [("Larger",10),("Smaller",-10),("Reset to 100%",0)] {
                    let item = sizes.addItem(withTitle:title,action:#selector(Board.resizeReading(_:)),keyEquivalent:"")
                    item.target = board
                    item.tag = tag
                }
                menu.addItem(withTitle:"Text size",action:nil,keyEquivalent:"").submenu = sizes
            }
            menu.addItem(.separator())
        }
        add(board.pending === self ? "Cancel connection" : board.pending == nil ? "Connect to…" : "Connect here","link",#selector(connect),self)
        add("Toggle branch","arrow.triangle.branch",#selector(toggleBranch),self)
        menu.addItem(.separator())
        add("Delete card","trash",#selector(Board.delete(_:)),board)
        return menu
    }

    @objc func showMenu() {
        board.focus(self,revealCard:false)
        let button = shape.button("more")
        cardMenu().popUp(positioning:nil,at:CGPoint(x:button.minX,y:button.minY),in:self)
    }

    /// The cards that move with this one during a drag: for a group, those fully inside it when the drag starts.
    private var carried: [Card] = []

    override func rightMouseDown(with event:NSEvent) {
        if shape.button("collapse").contains(convert(event.locationInWindow,from:nil)) { toggleBranch() }
        else { super.rightMouseDown(with:event) }
    }

    override func mouseDown(with event: NSEvent) {
        let point = convert(event.locationInWindow,from:nil)
        if !collapsed && cornerRect.contains(point) {
            history.record()
            resizeStart = (event.locationInWindow,frame.size)
            board.focus(self,revealCard:false)
            return
        }
        if event.clickCount == 2 && point.y >= bounds.height-38
            && !CardLayout.buttons.contains(where:{ shape.button($0).contains(point) }) {
            openDocument()
            return
        }
        carried = group ? board.cards.filter { $0 !== self && frame.contains($0.frame) } : []
        guard controls == nil else { board.navigate(self); return }
        if generation != nil {
            // While an answer arrives the card stays a picture, but its buttons work.
            if shape.button("more").contains(point) { showMenu() }
            else if shape.button("expand").contains(point) { openDocument() }
            else if shape.button("collapse").contains(point) { toggleCollapse() }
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
        if let start = resizeStart {
            let point = event.locationInWindow
            let width = max(240,(start.size.width+(point.x-start.point.x)/board.scale).rounded())
            let height = max(160,(start.size.height+(start.point.y-point.y)/board.scale).rounded())
            guard frame.size != CGSize(width:width,height:height) else { return }
            frame = CGRect(x:frame.minX,y:frame.maxY-height,width:width,height:height)
            data["width"] = Int(width)
            data["height"] = Int(height)
            arrange()
            backdrop.updateLinks(of:self)
            return
        }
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
    override func mouseUp(with event: NSEvent) {
        if resizeStart != nil {
            resizeStart = nil
            board.changed()
        } else { history.recordSoon() }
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
