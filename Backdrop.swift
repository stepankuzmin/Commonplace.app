import AppKit

/// The dots and the links behind the cards. They are layers, so panning only moves them and draws nothing.
final class Backdrop: NSView {
    private let dots = CALayer()
    private let world = CALayer()
    private var curves: [Curve] = []
    /// The position in `board.links` of the link that was clicked last.
    var selected: Int? {
        didSet {
            guard selected != oldValue else { return }
            withoutAnimation { [oldValue,selected].compactMap { $0 }.filter(curves.indices.contains).forEach(color) }
        }
    }
    private var dotGrid: Grid?
    private var isDrawingDots = false
    private var needsSharpDots = false

    /// The dots drawn for one zoom. Drawing them takes up to a frame, so it happens in the background.
    private struct Grid: Sendable {
        let scale: CGFloat
        let spacing: CGFloat
        let pixels: CGFloat
        /// Whole pixels between dots, so that one tile can be repeated.
        let gap: CGFloat
        let size: CGSize
        let color: CGColor
        /// The zoom at which the dots would be exactly `gap` pixels apart.
        var exactScale: CGFloat { gap/pixels/spacing }

        init(_ scale:CGFloat,_ view:CGSize,_ pixels:CGFloat,_ color:CGColor) {
            self.scale = scale
            self.pixels = pixels
            self.color = color
            spacing = scale < 0.6 ? 72 : 24
            gap = max(4,(spacing*scale*pixels).rounded())
            // Room for zooming out until a new grid is ready, and for moving by one step.
            size = CGSize(width:ceil(view.width*pixels/0.6+2*gap),height:ceil(view.height*pixels/0.6+2*gap))
        }

        func draw() -> Bitmap? {
            guard let tile = CGContext(data:nil,width:Int(gap),height:Int(gap),bitsPerComponent:8,bytesPerRow:0,space:CGColorSpace(name:CGColorSpace.sRGB)!,
                bitmapInfo:CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue) else { return nil }
            tile.setFillColor(color)
            tile.fillEllipse(in:CGRect(x:0,y:0,width:1.6*pixels,height:1.6*pixels))
            guard let dot = tile.makeImage() else { return nil }
            return Bitmap(width:Int(size.width),height:Int(size.height)) { $0.draw(dot,in:CGRect(x:0,y:0,width:gap,height:gap),byTiling:true) }
        }
    }

    private final class Curve {
        let line = CAShapeLayer()
        let mark = CAShapeLayer()
        var box = CGRect.null
    }

    override init(frame:NSRect) {
        super.init(frame:frame)
        wantsLayer = true
        for layer in [dots,world] {
            layer.anchorPoint = .zero
            self.layer?.addSublayer(layer)
        }
    }
    required init?(coder:NSCoder) { fatalError() }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        recolor()
    }

    func recolor() {
        withoutAnimation { curves.indices.forEach(color) }
        sharpen(force:true)
    }

    private func color(_ i:Int) {
        let curve = curves[i], isSelected = i == selected
        curve.line.lineWidth = isSelected ? 3 : 1.5
        effectiveAppearance.performAsCurrentDrawingAppearance {
            curve.line.strokeColor = (isSelected ? blue : edgeColor).cgColor
            curve.mark.fillColor = blue.cgColor
        }
    }

    /// The link under a point on the canvas. The clickable area is wider than the line.
    func link(at point:CGPoint) -> Int? {
        curves.lastIndex {
            $0.line.superlayer != nil && $0.line.path!.copy(strokingWithWidth:12/board.scale,lineCap:.round,lineJoin:.round,miterLimit:1).contains(point)
        }
    }

    /// Matches the links after some were removed or replaced.
    func reset() {
        selected = nil
        withoutAnimation {
            while curves.count > board.links.count { curves.removeLast().line.removeFromSuperlayer() }
        }
        updateLinks()
    }

    /// Updates the links of one card, or all of them.
    func updateLinks(of card:Card? = nil) {
        withoutAnimation {
            while curves.count < board.links.count {
                let curve = Curve()
                curve.line.fillColor = nil
                curve.line.addSublayer(curve.mark)
                curves.append(curve)
                color(curves.count-1)
            }
            for (i,link) in board.links.enumerated() where card == nil || link.0 === card || link.1 === card { shape(i) }
        }
    }

    private func shape(_ i:Int) {
        let (a,b) = board.links[i], curve = curves[i]
        var start = CGPoint(x:a.frame.midX,y:a.frame.midY)
        curve.mark.path = nil
        if let passage = board.edges[i]["mindMapSelection"] as? String, let y = a.height(of:passage) {
            start = CGPoint(x:a.frame.maxX-2,y:min(a.frame.maxY-45,max(a.frame.minY+10,y)))
            curve.mark.path = CGPath(ellipseIn:CGRect(x:start.x-3,y:start.y-3,width:6,height:6),transform:nil)
        }
        let end = CGPoint(x:b.frame.minX > a.frame.maxX ? b.frame.minX+2 : b.frame.midX,y:b.frame.midY)
        let middle = (start.x+end.x)/2
        let path = CGMutablePath()
        path.move(to:start)
        path.addCurve(to:end,control1:CGPoint(x:middle,y:start.y),control2:CGPoint(x:middle,y:end.y))
        curve.line.path = path
        curve.box = path.boundingBox.insetBy(dx:-4,dy:-4)
        updateVisibility(curve,(a,b),in:board.bounds)
    }

    private func updateVisibility(_ curve:Curve,_ link:(Card,Card),in view:CGRect) {
        let visible = curve.box.intersects(view) && !link.0.isHidden && !link.1.isHidden
        guard visible != (curve.line.superlayer != nil) else { return }
        if visible { world.addSublayer(curve.line) } else { curve.line.removeFromSuperlayer() }
    }

    /// Matches the board after it moved or zoomed.
    func follow() {
        withoutAnimation {
            if frame != board.frame { frame = board.frame }
            let view = board.bounds, scale = board.scale
            world.setAffineTransform(CGAffineTransform(a:scale,b:0,c:0,d:scale,tx:-view.minX*scale,ty:-view.minY*scale))
            for (curve,link) in zip(curves,board.links) {
                updateVisibility(curve,link,in:view)
            }
            placeDots(view,scale)
        }
    }

    /// Draws the dots at the exact scale once zooming stops.
    func sharpen(force:Bool = false) {
        guard force || dotGrid?.scale != board.scale else { return }
        needsSharpDots = true
        drawDots()
    }

    private func placeDots(_ view:CGRect,_ scale:CGFloat) {
        guard let grid = dotGrid else { drawDots(); return }
        let stretch = scale/grid.exactScale, step = grid.spacing
        dots.setAffineTransform(CGAffineTransform(scaleX:stretch,y:stretch))
        dots.position = CGPoint(x:(floor(view.minX/step)*step-view.minX)*scale,y:(floor(view.minY/step)*step-view.minY)*scale)
        let needed = Grid(scale,bounds.size,grid.pixels,grid.color)
        if stretch < 0.85 || stretch > 1.4 || needed.spacing != step || grid.size.width*0.75 < bounds.width*grid.pixels+needed.gap
            || grid.size.height*0.75 < bounds.height*grid.pixels+needed.gap { drawDots() }
    }

    /// Until the new dots are ready, the old ones stay and stretch.
    private func drawDots() {
        guard !isDrawingDots else { return }
        isDrawingDots = true
        needsSharpDots = false
        var color = rule.cgColor
        effectiveAppearance.performAsCurrentDrawingAppearance { color = rule.cgColor }
        let grid = Grid(board.scale,bounds.size,window?.backingScaleFactor ?? 2,color)
        Task.detached(priority:.userInitiated) {
            let image = grid.draw()
            await self.show(grid,image)
        }
    }

    private func show(_ grid:Grid,_ image:Bitmap?) {
        isDrawingDots = false
        guard let image else { return }
        withoutAnimation {
            dots.bounds = CGRect(x:0,y:0,width:grid.size.width/grid.pixels,height:grid.size.height/grid.pixels)
            dots.contents = image.surface
        }
        dotGrid = grid
        follow()
        if needsSharpDots { drawDots() }
    }
}

/// Changes layers at once instead of fading them.
@MainActor func withoutAnimation(_ change:() -> Void) {
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    change()
    CATransaction.commit()
}
