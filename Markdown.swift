import AppKit

// Cards are drawn on background threads, so nothing in this file may depend on the main thread.

let blue = adaptive(NSColor(srgbRed:0.24,green:0.33,blue:0.73,alpha:1),NSColor(srgbRed:0.55,green:0.67,blue:1,alpha:1))
let canvasColor = adaptive(NSColor(srgbRed:0.965,green:0.958,blue:0.936,alpha:1),NSColor(white:0.10,alpha:1))
let ink = adaptive(NSColor(white:0.15,alpha:1),NSColor(white:0.93,alpha:1))
let stone = adaptive(NSColor(srgbRed:0.49,green:0.47,blue:0.43,alpha:1),NSColor(white:0.73,alpha:1))
let paper = adaptive(NSColor(srgbRed:0.995,green:0.991,blue:0.982,alpha:1),NSColor(white:0.15,alpha:1))
let rule = adaptive(NSColor(srgbRed:0.88,green:0.86,blue:0.82,alpha:1),NSColor(white:0.27,alpha:1))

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
            var color = ink
            var prefix = ""
            var ordered = false
            var code = false
            var table: NSTextTable?
            var row = 0
            for part in parts.reversed() {
                switch part.kind {
                case .header(let level):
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
