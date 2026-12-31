// Drives one running copy of the app by its process id. It never moves the pointer or takes the keyboard focus.
// Usage: ui PID COMMAND [ARGUMENT...]. SKILL.md lists the commands. `verify ui` finds the process id.
import AppKit
import ApplicationServices
import Vision

func fail(_ message: String) -> Never {
    FileHandle.standardError.write((message + "\n").data(using: .utf8)!)
    exit(1)
}

let arguments = Array(CommandLine.arguments.dropFirst())
guard arguments.count >= 2, let pid = pid_t(arguments[0]) else { fail("Usage: ui PID COMMAND [ARGUMENT...]") }
guard AXIsProcessTrusted() else { fail("Allow the terminal app in System Settings > Privacy & Security > Accessibility.") }
let app = AXUIElementCreateApplication(pid)

// What accessibility says about the app.

struct Element {
    let element: AXUIElement
    let depth: Int
    let role: String
    let label: String
    let value: String
    let frame: CGRect
    let isEnabled: Bool
    let isFocused: Bool
}

func read(_ element: AXUIElement, _ name: String) -> AnyObject? {
    var value: AnyObject?
    return AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success ? value : nil
}

func text(_ element: AXUIElement, _ name: String) -> String {
    let value = read(element, name)
    return (value as? String) ?? (value as? NSNumber)?.stringValue ?? ""
}

func frame(_ element: AXUIElement) -> CGRect {
    var (origin, size) = (CGPoint.zero, CGSize.zero)
    if let value = read(element, kAXPositionAttribute) { AXValueGetValue(value as! AXValue, .cgPoint, &origin) }
    if let value = read(element, kAXSizeAttribute) { AXValueGetValue(value as! AXValue, .cgSize, &size) }
    return CGRect(origin: origin, size: size)
}

func collect(_ element: AXUIElement, _ depth: Int, _ found: inout [Element]) {
    // In a panel for files these list what the person has on this Mac. The app itself has none.
    if [kAXOutlineRole, kAXBrowserRole, kAXTableRole].contains(text(element, kAXRoleAttribute)) { return }
    let label = [kAXDescriptionAttribute, kAXTitleAttribute].map { text(element, $0) }.first { !$0.isEmpty } ?? ""
    let isEnabled = (read(element, kAXEnabledAttribute) as? Bool) ?? true
    let isFocused = (read(element, kAXFocusedAttribute) as? Bool) ?? false
    found.append(Element(element: element, depth: depth, role: text(element, kAXRoleAttribute), label: label, value: text(element, kAXValueAttribute), frame: frame(element), isEnabled: isEnabled, isFocused: isFocused))
    for child in read(element, kAXChildrenAttribute) as? [AXUIElement] ?? [] { collect(child, depth + 1, &found) }
}

func windows() -> [AXUIElement] { read(app, kAXWindowsAttribute) as? [AXUIElement] ?? [] }

/// The app describes its window only after someone has asked for it once, so the first answer can be empty.
func tree() -> [Element] {
    for _ in 0..<20 {
        var found: [Element] = []
        for window in windows() { collect(window, 0, &found) }
        if found.contains(where: { $0.label == "Settings" }) { return found }
        usleep(100_000)
    }
    fail("Process \(pid) does not describe its window.")
}


// The window. Places are points from the top left corner of its content, below the title bar.

/// A new window is known to accessibility a moment before the screen has it.
func patiently<Found>(_ find: () -> Found?) -> Found {
    for _ in 0..<20 {
        if let found = find() { return found }
        usleep(100_000)
    }
    fail("Process \(pid) shows no window.")
}

func mainWindow() -> AXUIElement {
    patiently { windows().first { text($0, kAXSubroleAttribute) == kAXStandardWindowSubrole } }
}

func windowNumber() -> CGWindowID {
    let title = text(mainWindow(), kAXTitleAttribute)
    return patiently {
        let list = CGWindowListCopyWindowInfo([.excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
        let own = list.first { $0[kCGWindowOwnerPID as String] as? pid_t == pid && $0[kCGWindowLayer as String] as? Int == 0 && $0[kCGWindowName as String] as? String == title }
        return own?[kCGWindowNumber as String] as? CGWindowID
    }
}

func content() -> CGRect {
    let whole = frame(mainWindow())
    return CGRect(x: whole.minX, y: whole.minY + 32, width: whole.width, height: whole.height - 32)
}

// Input, sent to the process and not to the screen.

func send(_ event: CGEvent?, _ flags: CGEventFlags = []) {
    guard let event else { fail("macOS made no event.") }
    event.flags = flags
    event.postToPid(pid)
    usleep(30_000)
}

typealias SetPlace = @convention(c) (CGEvent, CGPoint) -> Void
/// macOS has no public way to say where in its window an event is, and guesses wrong for a process in the background.
let setPlace = unsafeBitCast(dlsym(UnsafeMutableRawPointer(bitPattern: -2), "CGEventSetWindowLocation"), to: SetPlace?.self)

/// Tells an event which window it belongs to, so it arrives there even when another window covers it.
func aim(_ event: CGEvent?, _ at: CGPoint) {
    guard let event, let setPlace else { fail("macOS made no event.") }
    let (number, area) = (Int64(windowNumber()), content())
    event.location = CGPoint(x: area.minX + at.x, y: area.minY + at.y)
    for field: UInt32 in [51, 91, 92] { event.setIntegerValueField(CGEventField(rawValue: field)!, value: number) }
    setPlace(event, CGPoint(x: at.x, y: at.y + 32))
}

func mouse(_ kind: CGEventType, _ at: CGPoint, _ count: Int = 1, _ flags: CGEventFlags = []) {
    let button: CGMouseButton = kind == .rightMouseDown || kind == .rightMouseUp ? .right : .left
    let event = CGEvent(mouseEventSource: nil, mouseType: kind, mouseCursorPosition: at, mouseButton: button)
    event?.setIntegerValueField(.mouseEventClickState, value: Int64(count))
    aim(event, at)
    send(event, flags)
}

func click(_ at: CGPoint, _ count: Int, _ flags: CGEventFlags = []) {
    mouse(.mouseMoved, at)
    for number in 1...max(count, 1) {
        mouse(.leftMouseDown, at, number, flags)
        mouse(.leftMouseUp, at, number, flags)
    }
}

func rightClick(_ at: CGPoint) {
    mouse(.mouseMoved, at)
    mouse(.rightMouseDown, at)
    mouse(.rightMouseUp, at)
}

let codes: [String: CGKeyCode] = ["enter": 36, "tab": 48, "space": 49, "backspace": 51, "escape": 53, "left": 123, "right": 124, "down": 125, "up": 126, "home": 115, "pageup": 116, "end": 119, "pagedown": 121, "delete": 117, "f2": 120,
    "a": 0, "s": 1, "d": 2, "f": 3, "h": 4, "g": 5, "z": 6, "x": 7, "c": 8, "v": 9, "b": 11, "q": 12, "w": 13, "e": 14, "r": 15, "y": 16, "t": 17, "1": 18, "2": 19, "3": 20, "4": 21, "6": 22, "5": 23, "=": 24, "9": 25, "7": 26, "-": 27, "8": 28, "0": 29,
    "o": 31, "u": 32, "i": 34, "p": 35, "l": 37, "j": 38, "k": 40, ",": 43, "/": 44, "n": 45, "m": 46, ".": 47]

func key(_ name: String) {
    var flags: CGEventFlags = []
    var parts = name == "-" ? ["-"] : name.components(separatedBy: "-")
    if name.hasSuffix("--") { parts = Array(parts.dropLast(2)) + ["-"] }
    for part in parts.dropLast() {
        switch part {
        case "cmd": flags.insert(.maskCommand)
        case "shift": flags.insert(.maskShift)
        case "alt": flags.insert(.maskAlternate)
        case "ctrl": flags.insert(.maskControl)
        default: fail("There is no key called \(part).")
        }
    }
    guard let last = parts.last, let code = codes[last] else { fail("There is no key called \(name).") }
    for isDown in [true, false] { send(CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: isDown), flags) }
}

func type(_ words: String) {
    for letter in words {
        for isDown in [true, false] {
            let event = CGEvent(keyboardEventSource: nil, virtualKey: 0, keyDown: isDown)
            let units = Array(String(letter).utf16)
            event?.keyboardSetUnicodeString(stringLength: units.count, unicodeString: units)
            send(event)
        }
    }
}

func drag(_ from: CGPoint, _ to: CGPoint, _ flags: CGEventFlags) {
    mouse(.mouseMoved, from)
    mouse(.leftMouseDown, from, 1, flags)
    for step in 1...10 {
        let share = Double(step) / 10
        mouse(.leftMouseDragged, CGPoint(x: from.x + (to.x - from.x) * share, y: from.y + (to.y - from.y) * share), 1, flags)
    }
    mouse(.leftMouseUp, to, 1, flags)
}

/// One turn of the wheel of a mouse.
func wheel(_ at: CGPoint, _ lines: Int32, _ flags: CGEventFlags) {
    mouse(.mouseMoved, at)
    let event = CGEvent(scrollWheelEvent2Source: nil, units: .line, wheelCount: 1, wheel1: lines, wheel2: 0, wheel3: 0)
    aim(event, at)
    send(event, flags)
}

/// What a trackpad says in each step of a gesture: the fingers touch it, move, and leave it.
let phases: [Int64] = [1] + Array(repeating: 2, count: 8) + [4]

/// Two fingers that scroll and then leave the trackpad. They do not flick, so nothing glides on.
func scroll(_ at: CGPoint, _ dx: Int32, _ dy: Int32, _ flags: CGEventFlags) {
    mouse(.mouseMoved, at)
    var (leftX, leftY) = (dx, dy)
    for (step, phase) in phases.enumerated() {
        let rest = Int32(phases.count - step)
        let (x, y) = (leftX / rest, leftY / rest)
        (leftX, leftY) = (leftX - x, leftY - y)
        let event = CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 2, wheel1: y, wheel2: x, wheel3: 0)
        event?.setIntegerValueField(.scrollWheelEventIsContinuous, value: 1)
        event?.setIntegerValueField(.scrollWheelEventScrollPhase, value: phase)
        aim(event, at)
        send(event, flags)
    }
}

// What the window shows.

func picture() -> Data {
    let path = NSTemporaryDirectory() + "commonplace-ui-\(getpid()).png"
    defer { try? FileManager.default.removeItem(atPath: path) }
    // A window that has just opened cannot be captured yet.
    for _ in 0..<5 {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
        process.arguments = ["-x", "-o", "-l", String(windowNumber()), path]
        process.standardError = FileHandle.nullDevice
        try? process.run()
        process.waitUntilExit()
        // It also reports success when it wrote nothing.
        if process.terminationStatus == 0, let picture = FileManager.default.contents(atPath: path) { return picture }
        usleep(300_000)
    }
    fail("No picture. Allow the terminal app in System Settings > Privacy & Security > Screen Recording.")
}

/// The window after it has looked the same for half a second, so that no animation or unfinished drawing is in the picture.
func stillPicture() -> Data {
    let limit = Date(timeIntervalSinceNow: 5)
    var (last, since) = (picture(), Date())
    while Date().timeIntervalSince(since) < 0.5 {
        guard Date() < limit else { fail("No picture, because the window did not stop moving for 5 seconds. Add `now` to take one while it moves.") }
        let next = picture()
        if next != last { (last, since) = (next, Date()) }
    }
    return last
}

func shoot(_ path: String, _ picture: Data) {
    do { try picture.write(to: URL(fileURLWithPath: path)) } catch { fail("The picture was not saved: \(error.localizedDescription)") }
}

/// The lines of text in the window, and where `words` are in each line that has them.
func readWindow(_ words: String?) -> [(line: String, place: CGRect)] {
    guard let image = NSImage(data: picture())?.cgImage(forProposedRect: nil, context: nil, hints: nil) else { fail("The picture cannot be read.") }
    let request = VNRecognizeTextRequest()
    request.usesLanguageCorrection = false
    try? VNImageRequestHandler(cgImage: image).perform([request])
    let area = content()
    let whole = CGSize(width: area.width, height: area.height + 32)
    return (request.results ?? []).compactMap { found in
        guard let best = found.topCandidates(1).first else { return nil }
        let range = words.map { best.string.range(of: $0) } ?? best.string.startIndex..<best.string.endIndex
        guard let range, let box = try? best.boundingBox(for: range)?.boundingBox else { return nil }
        return (best.string, CGRect(x: box.minX * whole.width, y: (1 - box.maxY) * whole.height - 32, width: box.width * whole.width, height: box.height * whole.height))
    }
}

/// Waits for words that are still fading in.
func places(_ words: String) -> [CGRect] {
    for _ in 0..<5 {
        let found = readWindow(words).map { $0.place }
        if !found.isEmpty { return found }
        usleep(300_000)
    }
    fail("The window does not show \(words.debugDescription).")
}

/// The things with a label that can be pressed. The canvas and a tab of the settings have the same label.
func button(_ label: String, _ index: Int) -> AXUIElement {
    let found = tree().filter { item in
        var names: CFArray?
        return item.label == label && AXUIElementCopyActionNames(item.element, &names) == .success && (names as? [String] ?? []).contains(kAXPressAction)
    }
    guard index >= 1, index <= found.count else { fail("\(label.debugDescription) can be pressed in \(found.count) places. `tree` lists what is there.") }
    return found[index - 1].element
}

/// Chooses a line of the menu bar, such as `File` and `Open…`.
func choose(_ path: [String]) {
    guard var place = read(app, kAXMenuBarAttribute) as! AXUIElement? else { fail("The app has no menu bar.") }
    for name in path {
        let below = (read(place, kAXChildrenAttribute) as? [AXUIElement] ?? []).flatMap { text($0, kAXRoleAttribute) == kAXMenuRole ? read($0, kAXChildrenAttribute) as? [AXUIElement] ?? [] : [$0] }
        guard let next = below.first(where: { text($0, kAXTitleAttribute) == name }) else { fail("The menu bar has no \(name.debugDescription).") }
        place = next
    }
    AXUIElementPerformAction(place, kAXPressAction as CFString)
}

/// Does something that copies, prints what was copied, and puts back what the person had on the clipboard.
func copied(_ words: [String]) {
    let board = NSPasteboard.general
    let before = (board.pasteboardItems ?? []).map { item in item.types.compactMap { type in item.data(forType: type).map { (type, $0) } } }
    let count = board.changeCount
    run(words)
    for _ in 0..<40 where board.changeCount == count { usleep(50_000) }
    guard board.changeCount != count else { fail("Nothing was copied.") }
    let result = board.string(forType: .string) ?? "(no text)"
    board.clearContents()
    board.writeObjects(before.map { parts in
        let item = NSPasteboardItem()
        parts.forEach { item.setData($0.1, forType: $0.0) }
        return item
    })
    print(result)
}

func run(_ words: [String]) {
    let (command, rest) = (words[0], Array(words.dropFirst()))
    func word(_ index: Int) -> String {
        guard index < rest.count else { fail("\(command) needs more arguments.") }
        return rest[index]
    }
    func number(_ index: Int) -> Double {
        guard let value = Double(word(index)) else { fail("\(command) needs a number instead of \(rest[index]).") }
        return value
    }
    func point(_ index: Int) -> CGPoint { CGPoint(x: number(index), y: number(index + 1)) }
    let flags: CGEventFlags = rest.last == "shift" ? .maskShift : rest.last == "ctrl" ? .maskControl : []
    let count = rest.count
    switch command {
    case "tree":
        let corner = content().origin
        for item in tree() where !(item.label.isEmpty && item.value.isEmpty) {
            let place = item.frame.offsetBy(dx: -corner.x, dy: -corner.y)
            let state = (item.isEnabled ? "" : " disabled") + (item.isFocused ? " focused" : "")
            print("\(String(repeating: " ", count: item.depth))\(item.role) \(item.label.debugDescription)\(item.value.isEmpty ? "" : " = " + item.value.debugDescription) at \(Int(place.midX)) \(Int(place.midY))\(state)")
        }
    case "press":
        let result = AXUIElementPerformAction(button(word(0), count > 1 ? Int(number(1)) : 1), kAXPressAction as CFString)
        guard result == .success else { fail("\(word(0).debugDescription) cannot be pressed (\(result.rawValue)).") }
    case "fill":
        // The field for the name in a panel for files has no label of its own. The words before it say what it is.
        let all = tree()
        let index = all.indices.first { at in
            [kAXTextFieldRole, kAXTextAreaRole].contains(all[at].role) && (all[at].label == word(0) || (at > 0 && all[at - 1].value == word(0)))
        }
        guard let index else { fail("There is no field called \(word(0).debugDescription).") }
        guard AXUIElementSetAttributeValue(all[index].element, kAXValueAttribute as CFString, word(1) as CFString) == .success else { fail("\(word(0).debugDescription) cannot be filled.") }
    case "wait":
        let limit = Date(timeIntervalSinceNow: count > 1 ? number(1) : 10)
        while !tree().contains(where: { $0.label.contains(word(0)) || $0.value.contains(word(0)) }) {
            guard Date() < limit else { fail("\(word(0).debugDescription) did not appear.") }
            usleep(200_000)
        }
    case "read": readWindow(nil).forEach { print("\(Int($0.place.midX)) \(Int($0.place.midY)) \($0.line)") }
    case "click": click(point(0), count > 2 && flags.isEmpty ? Int(number(2)) : 1, flags)
    case "right-click": rightClick(point(0))
    case "click-words":
        let place = places(word(0))[0]
        click(CGPoint(x: place.midX, y: place.midY), count > 1 ? Int(number(1)) : 1)
    case "select":
        let (from, to) = (places(word(0))[0], places(word(1))[0])
        drag(CGPoint(x: from.minX + 1, y: from.midY), CGPoint(x: to.maxX - 1, y: to.midY), [])
    case "drag": drag(point(0), point(2), flags)
    case "scroll": scroll(point(0), Int32(number(2)), Int32(number(3)), flags)
    case "wheel": wheel(point(0), Int32(number(2)), flags)
    case "key": key(word(0))
    case "type": type(word(0))
    case "menu": choose(rest)
    case "copied": copied(rest)
    case "shot": shoot(word(0), rest.last == "now" ? picture() : stillPicture())
    default: fail("There is no command called \(command).")
    }
}

run(Array(arguments.dropFirst()))
