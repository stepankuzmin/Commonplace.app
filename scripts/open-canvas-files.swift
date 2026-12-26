// Makes the app at the given path the default for .canvas files.
import AppKit
import UniformTypeIdentifiers

let app = URL(fileURLWithPath: CommandLine.arguments[1])
let canvas = UTType(filenameExtension: "canvas")!
NSWorkspace.shared.setDefaultApplication(at: app, toOpen: canvas) { error in
    if let error {
        print("Could not make \(app.path) the default for .canvas files: \(error.localizedDescription)")
        exit(1)
    }
    print("\(app.path) now opens .canvas files")
    exit(0)
}
RunLoop.main.run()
