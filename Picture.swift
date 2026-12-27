import AppKit

/// Where the parts of a card go. The picture and the real controls share it, so swapping them moves nothing.
struct CardLayout: Sendable {
    let size: CGSize
    let group: Bool
    /// Whether the header has a fourth button that asks for the answer again.
    var retry = false
    static let inset = NSSize(width:12,height:14)
    static let buttons = ["expand","edit","ask","retry"]

    var port: CGRect { CGRect(x:2,y:size.height-34,width:28,height:30) }
    var title: CGRect { CGRect(x:30,y:size.height-28,width:max(0,size.width-(retry ? 163 : 133)),height:18) }
    var line: CGRect { CGRect(x:0,y:size.height-38,width:size.width,height:1) }
    var text: CGRect {
        CGRect(x:2,y:group ? max(2,size.height-95) : 6,width:max(1,size.width-4),height:max(1,group ? 55 : size.height-45))
    }
    func button(_ name:String) -> CGRect {
        CGRect(x:size.width-34-CGFloat(Self.buttons.firstIndex(of:name)!)*30,y:size.height-34,width:28,height:30)
    }
}

/// A bitmap in memory that the display system can read directly. A CGImage would be copied on the main thread first.
struct Bitmap: @unchecked Sendable {
    let surface: IOSurface

    init?(width:Int,height:Int,draw:(CGContext) -> Void) {
        guard width > 0, height > 0, let surface = IOSurface(properties:[.width:width,.height:height,.bytesPerElement:4,
            .pixelFormat:UInt32(0x42475241)]) else { return nil } // 'BGRA'
        let colors = CGColorSpace(name:CGColorSpace.sRGB)!
        IOSurfaceSetValue(surface,kIOSurfaceColorSpace,CGColorSpace.sRGB)
        surface.lock(options:[],seed:nil)
        defer { surface.unlock(options:[],seed:nil) }
        guard let context = CGContext(data:surface.baseAddress,width:width,height:height,bitsPerComponent:8,bytesPerRow:surface.bytesPerRow,
            space:colors,bitmapInfo:CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue) else { return nil }
        context.clear(CGRect(x:0,y:0,width:width,height:height))
        draw(context)
        self.surface = surface
    }
}

/// Everything needed to draw one card away from the main thread.
struct CardDrawing: Sendable {
    let layout: CardLayout
    let raw: String
    let prepared: Formatted?
    let isMarkdown: Bool
    let kind: String
    let textSize: CGFloat
    let passages: [String]
    let generating: Bool
    let offset: CGFloat
    /// The part of the card to cover, lined up with the pixels of the display.
    let area: CGRect
    let pixelsPerPoint: CGFloat
    let appearance: NSAppearance.Name

    struct Picture: @unchecked Sendable {
        let text: NSAttributedString
        let image: Bitmap?
        let textHeight: CGFloat
        /// How far down the text each linked passage is.
        let passages: [String:CGFloat]
    }

    /// Formatted text made in the background. Nothing changes it after it is made.
    struct Formatted: @unchecked Sendable { let text: NSAttributedString }

    static var link: [NSAttributedString.Key:Any] { [.foregroundColor:blue,.underlineStyle:1] }

    static func text(_ raw:String, isMarkdown:Bool, size:CGFloat) -> NSAttributedString {
        isMarkdown ? Markdown.render(raw,size:size)
            : NSAttributedString(string:raw,attributes:[.font:NSFont.systemFont(ofSize:15),.foregroundColor:ink])
    }

    static func title(_ text:String) -> String {
        text.split(separator:"\n",maxSplits:1).first.map { $0.trimmingCharacters(in:CharacterSet(charactersIn:"# ")) } ?? "Untitled"
    }

    func draw() -> Picture {
        var picture = Picture(text:NSAttributedString(),image:nil,textHeight:0,passages:[:])
        NSAppearance(named:appearance)?.performAsCurrentDrawingAppearance { picture = drawInAppearance() }
        return picture
    }

    private func drawInAppearance() -> Picture {
        let text = prepared?.text ?? Self.text(raw,isMarkdown:isMarkdown,size:textSize)
        let storage = NSTextStorage(attributedString:text)
        let manager = NSLayoutManager()
        let container = NSTextContainer(size:CGSize(width:layout.text.width-2*CardLayout.inset.width,height:.greatestFiniteMagnitude))
        manager.addTextContainer(container)
        storage.addLayoutManager(manager)
        storage.enumerateAttribute(.link,in:NSRange(location:0,length:storage.length)) { link,range,_ in
            if link != nil { storage.addAttributes(CardDrawing.link,range:range) }
        }
        var found: [String:CGFloat] = [:]
        for passage in passages {
            let range = (text.string as NSString).range(of:passage)
            guard range.location != NSNotFound else { continue }
            storage.addAttribute(.backgroundColor,value:blue.withAlphaComponent(0.14),range:range)
            found[passage] = manager.boundingRect(forGlyphRange:manager.glyphRange(forCharacterRange:range,actualCharacterRange:nil),in:container).midY
        }
        manager.ensureLayout(for:container)
        let height = manager.usedRect(for:container).maxY + 2*CardLayout.inset.height
        let width = Int((area.width*pixelsPerPoint).rounded()), rows = Int((area.height*pixelsPerPoint).rounded())
        let image = Bitmap(width:width,height:rows) { context in
            context.scaleBy(x:pixelsPerPoint,y:pixelsPerPoint)
            context.translateBy(x:-area.minX,y:-area.minY)
            NSGraphicsContext.current = NSGraphicsContext(cgContext:context,flipped:false)
            defer { NSGraphicsContext.current = nil }
            drawHeader(isMarkdown ? Self.title(text.string) : kind.capitalized)
            let frame = layout.text
            context.clip(to:frame)
            // AppKit moves a text view up and left to whole pixels, so do the same.
            context.translateBy(x:area.minX+((frame.minX-area.minX)*pixelsPerPoint).rounded(.down)/pixelsPerPoint,
                                y:area.minY+((frame.maxY-area.minY)*pixelsPerPoint).rounded(.up)/pixelsPerPoint)
            context.scaleBy(x:1,y:-1)
            NSGraphicsContext.current = NSGraphicsContext(cgContext:context,flipped:true)
            let origin = CGPoint(x:CardLayout.inset.width,y:CardLayout.inset.height-offset)
            let glyphs = manager.glyphRange(forBoundingRect:CGRect(x:0,y:-origin.y,width:frame.width,height:frame.height),in:container)
            manager.drawBackground(forGlyphRange:glyphs,at:origin)
            manager.drawGlyphs(forGlyphRange:glyphs,at:origin)
        }
        return Picture(text:text,image:image,textHeight:height,passages:found)
    }

    /// Draws a card title in its place in the header. The picture and the live controls both draw it this way.
    static func drawTitle(_ title:String,in frame:CGRect) {
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineBreakMode = .byTruncatingTail
        title.draw(in:frame.insetBy(dx:2,dy:0),withAttributes:[.font:NSFont.systemFont(ofSize:13,weight:.semibold),
                                                                .foregroundColor:ink,.paragraphStyle:paragraph])
    }

    private func drawHeader(_ title:String) {
        rule.setFill()
        layout.line.fill()
        Self.drawTitle(title,in:layout.title)
        symbol("circle.fill",layout.port,blue,.init(pointSize:8,weight:.medium))
        symbol("arrow.up.left.and.arrow.down.right",layout.button("expand"),stone)
        guard isMarkdown else { return }
        symbol("pencil",layout.button("edit"),stone)
        symbol(generating ? "stop.circle.fill" : "bubble.left",layout.button("ask"),stone)
        if layout.retry { symbol("arrow.clockwise",layout.button("retry"),blue) }
    }

    private func symbol(_ name:String,_ frame:CGRect,_ color:NSColor,_ shape:NSImage.SymbolConfiguration = .init(scale:.medium)) {
        Self.drawSymbol(name,in:frame,color,shape)
    }

    /// Draws a symbol in the middle of a header button. The picture and the live buttons both draw it this way.
    static func drawSymbol(_ name:String,in frame:CGRect,_ color:NSColor,_ shape:NSImage.SymbolConfiguration = .init(scale:.medium)) {
        guard let image = NSImage(systemSymbolName:name,accessibilityDescription:nil)?.withSymbolConfiguration(shape),
              let context = NSGraphicsContext.current?.cgContext else { return }
        let place = CGRect(x:frame.midX-image.size.width/2,y:frame.midY-image.size.height/2,width:image.size.width,height:image.size.height)
        context.beginTransparencyLayer(in:place,auxiliaryInfo:nil)
        image.draw(in:place)
        color.setFill()
        place.fill(using:.sourceAtop)
        context.endTransparencyLayer()
    }
}
