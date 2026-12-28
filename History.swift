import AppKit
import CryptoKit

/// Every finished change to the canvas, for undo and redo. The window uses it as its undo manager.
/// Each canvas has a log in `folder`, so its changes can still be undone after quitting.
final class History: UndoManager {
    static var folder = URL.applicationSupportDirectory.appending(path:"MindMap/History")

    private typealias Difference = CollectionDifference<NSDictionary>
    private struct Step { let nodes: Difference, edges: Difference }
    /// JSON on its way to the background queue. Nothing changes it after it is made.
    private struct Entry: @unchecked Sendable { let json: Record }

    private var nodes: [NSDictionary] = []
    private var edges: [NSDictionary] = []
    private var steps: [Step] = []
    /// How many steps are done. The rest were undone and can be redone.
    private var position = 0
    private var log = History.unsaved()
    /// The canvas before the first step, until the log has it.
    private var start: Entry?
    private var isScheduled = false
    private let queue = DispatchQueue(label:"History",qos:.utility)

    private static func unsaved() -> URL { .temporaryDirectory.appending(path:UUID().uuidString + ".jsonl") }
    private static func log(for file:URL) -> URL {
        let name = SHA256.hash(data:Data(file.standardizedFileURL.path.utf8)).map { String(format:"%02x",$0) }.joined()
        return folder.appending(path:name + ".jsonl")
    }

    // MARK: Undo and redo

    // Text fields without their own undo manager register typing here. That typing is undone first.
    override var canUndo: Bool { super.canUndo || position > 0 || isAnswering }
    override var canRedo: Bool { super.canRedo || (position < steps.count && !isAnswering) }
    override func undo() {
        if super.canUndo { super.undo(); return }
        board.cards.forEach { $0.stop() }
        travel(forward:false)
    }
    override func redo() {
        if super.canRedo { super.redo() } else if canRedo { travel(forward:true) }
    }
    private var isAnswering: Bool { board.cards.contains { $0.generation != nil } }

    private func travel(forward:Bool) {
        record()
        guard forward ? position < steps.count : position > 0, move(forward:forward) else { return }
        write(["redo":forward])
        board.show(nodes,edges)
    }

    private func move(forward:Bool) -> Bool {
        let index = forward ? position : position-1
        guard steps.indices.contains(index) else { return false }
        let step = steps[index]
        guard let newNodes = nodes.applying(forward ? step.nodes : step.nodes.inverse()),
              let newEdges = edges.applying(forward ? step.edges : step.edges.inverse()) else { return false }
        (nodes,edges) = (newNodes,newEdges)
        position += forward ? 1 : -1
        return true
    }

    // MARK: Recording

    /// Records after the current event, so an action that changes several things is one step.
    func recordSoon() {
        guard !isScheduled else { return }
        isScheduled = true
        DispatchQueue.main.async {
            self.isScheduled = false
            self.record()
        }
    }

    /// Turns everything that changed since the last step into a new one, which replaces the undone steps.
    func record() {
        let now = current()
        let step = Step(nodes:Self.difference(nodes,now.nodes),edges:Self.difference(edges,now.edges))
        guard !step.nodes.isEmpty || !step.edges.isEmpty else { return }
        add(step)
        (nodes,edges) = now
        removeAllActions()
        write(["nodes":Self.json(step.nodes),"edges":Self.json(step.edges)])
    }

    private func add(_ step:Step) {
        steps.removeSubrange(position...)
        steps.append(step)
        position += 1
    }

    /// The canvas without the answers that are still arriving. Each becomes one step when it is finished.
    private func current() -> (nodes:[NSDictionary],edges:[NSDictionary]) {
        let edges = board.edges.map { $0 as NSDictionary }
        guard isAnswering else { return (board.cards.map { $0.data as NSDictionary },edges) }
        let recorded = Dictionary(uniqueKeysWithValues:nodes.map { ($0["id"] as! String,$0) })
        let nodes = board.cards.compactMap { $0.generation == nil ? $0.data as NSDictionary : recorded[$0.id] }
        let ids = Set(nodes.map { $0["id"] as! String })
        return (nodes,edges.filter { ids.contains($0["fromNode"] as! String) && ids.contains($0["toNode"] as! String) })
    }

    private static func difference(_ old:[NSDictionary],_ new:[NSDictionary]) -> Difference {
        guard old.count == new.count else { return new.difference(from:old) }
        // Comparing place by place stays fast when a large group moves.
        return Difference(old.indices.filter { old[$0] != new[$0] }.flatMap {
            [.remove(offset:$0,element:old[$0],associatedWith:nil),.insert(offset:$0,element:new[$0],associatedWith:nil)]
        })!
    }

    // MARK: The log

    /// Starts an empty history for the canvas on the board.
    func reset() {
        let now = current()
        (nodes,edges,steps,position) = (now.nodes,now.edges,[],0)
        start = Entry(json:["nodes":nodes,"edges":edges])
        log = Self.unsaved()
        removeAllActions()
    }

    /// Continues the history of a file that was just loaded. If another app changed the file, that is one step.
    func open(_ file:URL) {
        queue.sync {}
        log = Self.log(for:file)
        guard let data = try? Data(contentsOf:log) else { return }
        let now = (nodes,edges)
        if replay(data) {
            start = nil
            record()
        } else {
            // The log is damaged. The first new step replaces it.
            (nodes,edges,steps,position) = (now.0,now.1,[],0)
        }
    }

    private func replay(_ data:Data) -> Bool {
        for (i,line) in data.split(separator:UInt8(ascii:"\n")).enumerated() {
            guard let entry = try? JSONSerialization.jsonObject(with:line) as? Record else { return false }
            if let forward = entry["redo"] as? Bool {
                guard move(forward:forward) else { return false }
                continue
            }
            guard let nodes = entry["nodes"] as? [NSDictionary], let edges = entry["edges"] as? [NSDictionary] else { return false }
            if i == 0 {
                (self.nodes,self.edges) = (nodes,edges)
            } else {
                guard let nodes = Self.difference(nodes), let edges = Self.difference(edges) else { return false }
                add(Step(nodes:nodes,edges:edges))
                guard let newNodes = self.nodes.applying(nodes), let newEdges = self.edges.applying(edges) else { return false }
                (self.nodes,self.edges) = (newNodes,newEdges)
            }
        }
        return true
    }

    /// Takes the history along when the canvas is saved as another file.
    func copy(to file:URL) {
        let old = log, new = Self.log(for:file)
        log = new
        save {
            try? FileManager.default.removeItem(at:new)
            if FileManager.default.fileExists(atPath:old.path) { try FileManager.default.copyItem(at:old,to:new) }
        }
    }

    /// Removes the history of a file that a new canvas replaces.
    func forget(_ file:URL) {
        let log = Self.log(for:file)
        save { if FileManager.default.fileExists(atPath:log.path) { try FileManager.default.removeItem(at:log) } }
    }

    /// Waits until the log is on disk.
    func finish() { queue.sync {} }

    private func write(_ json:Record) {
        let entry = Entry(json:json), start = start, log = log
        self.start = nil
        save {
            func line(_ entry:Entry) throws -> Data {
                try JSONSerialization.data(withJSONObject:entry.json,options:.withoutEscapingSlashes) + Data("\n".utf8)
            }
            if let start { try line(start).write(to:log,options:.atomic) }
            let handle = try FileHandle(forWritingTo:log)
            defer { try? handle.close() }
            try handle.seekToEnd()
            try handle.write(contentsOf:line(entry))
        }
    }

    private func save(_ work:@escaping @Sendable () throws -> Void) {
        let folder = Self.folder
        queue.async {
            do {
                try FileManager.default.createDirectory(at:folder,withIntermediateDirectories:true)
                try work()
            } catch { DispatchQueue.main.async { files.report(error) } }
        }
    }

    private static func json(_ difference:Difference) -> [Record] {
        difference.map {
            switch $0 {
            case .remove(let offset,let element,_): ["at":offset,"old":element]
            case .insert(let offset,let element,_): ["at":offset,"new":element]
            }
        }
    }
    private static func difference(_ json:[NSDictionary]) -> Difference? {
        Difference(json.compactMap { change in
            guard let offset = change["at"] as? Int else { return nil }
            if let old = change["old"] as? NSDictionary { return .remove(offset:offset,element:old,associatedWith:nil) }
            if let new = change["new"] as? NSDictionary { return .insert(offset:offset,element:new,associatedWith:nil) }
            return nil
        })
    }
}

/// Undoes typing first, then changes to the canvas.
final class TypingHistory: UndoManager {
    override var canUndo: Bool { super.canUndo || history.canUndo }
    override var canRedo: Bool { super.canRedo || history.canRedo }
    override func undo() { if super.canUndo { super.undo() } else { history.undo() } }
    override func redo() { if super.canRedo { super.redo() } else { history.redo() } }
}
