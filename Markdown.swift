import AppKit

// Cards are drawn on background threads, so nothing in this file may depend on the main thread.

private func palette(_ light:Int,_ dark:Int) -> NSColor {
    func color(_ rgb:Int) -> NSColor {
        NSColor(srgbRed:CGFloat(rgb >> 16)/255,green:CGFloat((rgb >> 8) & 255)/255,blue:CGFloat(rgb & 255)/255,alpha:1)
    }
    return adaptive(color(light),color(dark))
}

let blue = palette(0x3b5bcc,0x8faaf0)
let canvasColor = palette(0xf5f3ee,0x1a1918)
let ink = palette(0x191713,0xefece5)
let bodyInk = palette(0x3b3833,0xcfccc4)
let stone = palette(0x7c776d,0x94908a)
let paper = palette(0xfdfcfa,0x201f1d)
let rule = palette(0xe4e1d8,0x2e2c29)
let headerColor = palette(0xf7f5f0,0x262523)
let barColor = palette(0xfaf9f5,0x1e1d1b)
let edgeColor = palette(0xcdc9be,0x3d3b37)
let focusColor = palette(0xb9b4a8,0x4c4945)

func adaptive(_ light:NSColor, _ dark:NSColor) -> NSColor {
    NSColor(name:nil) { appearance in
        appearance.bestMatch(from:[.darkAqua,.aqua]) == .darkAqua ? dark : light
    }
}

enum Markdown {
    static func render(_ source:String, size:CGFloat) -> NSAttributedString {
        guard let parsed = try? AttributedString(markdown:source) else {
            return NSAttributedString(string:source)
        }
        let output = NSMutableAttributedString()
        var last: Int?
        var tables = [Int:NSTextTable]()
        var previous: [NSAttributedString.Key:Any] = [:]
        for run in parsed.runs {
            guard let parts = run.presentationIntent?.components, let block = parts.first else { continue }
            let paragraph = NSMutableParagraphStyle()
            paragraph.lineSpacing = 5
            paragraph.paragraphSpacing = 13
            var font = NSFont(name:"Charter",size:16) ?? .systemFont(ofSize:16)
            var color = bodyInk
            var prefix = ""
            var ordered = false
            var code = false
            var table: NSTextTable?
            var row = 0
            for part in parts.reversed() {
                switch part.kind {
                case .header(let level):
                    color = ink
                    font = .systemFont(ofSize:level == 1 ? 23 : level == 2 ? 19 : 16,weight:.semibold)
                    paragraph.paragraphSpacingBefore = 9
                    paragraph.lineSpacing = 2
                case .orderedList: ordered = true
                case .unorderedList: ordered = false
                case .listItem(let n):
                    prefix = ordered ? "\(n).  " : "•   "
                    paragraph.firstLineHeadIndent = paragraph.headIndent
                    paragraph.headIndent += 21
                    paragraph.paragraphSpacing = 7
                case .blockQuote:
                    paragraph.headIndent = 14
                    paragraph.firstLineHeadIndent = 14
                    color = stone
                case .codeBlock: code = true
                case .table(let columns):
                    let grid = tables[part.identity] ?? NSTextTable()
                    grid.numberOfColumns = columns.count
                    grid.layoutAlgorithm = .fixedLayoutAlgorithm
                    grid.collapsesBorders = true
                    tables[part.identity] = grid
                    table = grid
                case .tableRow(let index): row = index
                case .tableCell(let column):
                    guard let table else { break }
                    let cell = NSTextTableBlock(table:table,startingRow:row,rowSpan:1,startingColumn:column,columnSpan:1)
                    cell.setWidth(6,type:.absoluteValueType,for:.padding)
                    cell.setWidth(1,type:.absoluteValueType,for:.border,edge:.maxY)
                    cell.setBorderColor(rule)
                    cell.setContentWidth(100/CGFloat(table.numberOfColumns),type:.percentageValueType)
                    paragraph.textBlocks = [cell]
                    paragraph.lineSpacing = 2
                    paragraph.paragraphSpacing = 0
                    font = .systemFont(ofSize:13,weight:row == 0 ? .semibold : .regular)
                    if row == 0 { color = stone }
                default: break
                }
            }
            if last != nil && last != block.identity {
                output.append(NSAttributedString(string:"\n",attributes:previous))
            }
            let intent = run.inlinePresentationIntent ?? []
            code = code || intent.contains(.code)
            if code { font = .monospacedSystemFont(ofSize:13,weight:.regular) }
            var traits = font.fontDescriptor.symbolicTraits
            if intent.contains(.stronglyEmphasized) { traits.insert(.bold) }
            if intent.contains(.emphasized) { traits.insert(.italic) }
            if traits != font.fontDescriptor.symbolicTraits {
                font = NSFont(descriptor:font.fontDescriptor.withSymbolicTraits(traits),size:font.pointSize) ?? font
            }
            font = font.withSize(font.pointSize * size)
            var attributes: [NSAttributedString.Key:Any] = [.font:font,.foregroundColor:color,.paragraphStyle:paragraph]
            if code { attributes[.backgroundColor] = rule.withAlphaComponent(0.38) }
            if intent.contains(.strikethrough) { attributes[.strikethroughStyle] = 1 }
            if let url = run.link, ["http","https"].contains(url.scheme?.lowercased() ?? "") {
                attributes[.link] = url
            }
            var text = String(parsed.characters[run.range])
            if intent.contains(.softBreak) { text = " " }
            if last != block.identity { text = prefix + text }
            output.append(NSAttributedString(string:text,attributes:attributes))
            previous = [.paragraphStyle:paragraph,.font:font]
            last = block.identity
        }
        if (previous[.paragraphStyle] as? NSParagraphStyle)?.textBlocks.isEmpty == false {
            output.append(NSAttributedString(string:"\n",attributes:previous))
        }
        return output
    }
}
