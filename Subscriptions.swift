import Foundation

enum Subscription {
    static func answer(provider: String, prompt: String) async throws -> String {
        let fm = FileManager.default
        let home = fm.homeDirectoryForCurrentUser.path
        let directories = [home + "/.local/bin", "/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"]
        let command: String
        let arguments: [String]
        switch provider {
        case "Claude Code":
            command = "claude"
            arguments = ["--print", "--restricted", "--tools", "", "--strict-mcp-config",
                         "--disable-slash-commands", "--no-session-persistence", "--output-format", "text"]
        case "Codex":
            command = "codex"
            arguments = ["exec", "--ephemeral", "--ignore-user-config", "--skip-git-repo-check",
                         "--sandbox", "read-only", "--no-subagents", "--disable", "shell_tool",
                         "--disable", "apps", "--disable", "plugins", "-c", "web_search=\"disabled\"", "-"]
        default:
            throw failure("Choose a provider in MindMap Settings.")
        }
        guard let executable = directories.map({ $0 + "/" + command }).first(where: fm.isExecutableFile) else {
            throw failure("Install \(provider) and sign in before asking a question.")
        }
        let folder = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try fm.createDirectory(at: folder, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])
        defer { try? fm.removeItem(at: folder) }

        let process = Process()
        process.executableURL = URL(fileURLWithPath: executable)
        process.currentDirectoryURL = folder
        process.arguments = arguments
        // Keep API keys and inherited agent sessions out of subscription requests.
        process.environment = ["HOME": home, "PATH": directories.joined(separator: ":"),
                               "TMPDIR": folder.path, "LANG": "en_US.UTF-8", "USER": NSUserName()]
        let input = folder.appendingPathComponent("input")
        try Data(prompt.utf8).write(to: input)
        let handle = try FileHandle(forReadingFrom: input)
        try fm.removeItem(at: input)
        defer { try? handle.close() }
        process.standardInput = handle
        let output = Pipe()
        process.standardOutput = output
        process.standardError = FileHandle.nullDevice
        try Task.checkCancellation()
        try process.run()
        return try await withTaskCancellationHandler {
            let bytes = try output.fileHandleForReading.readToEnd() ?? Data()
            process.waitUntilExit()
            try Task.checkCancellation()
            let text = String(decoding: bytes, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
            guard process.terminationStatus == 0, !text.isEmpty else {
                throw failure("\(provider) could not answer. Check your sign-in and usage limits in \(command).")
            }
            return text
        } onCancel: {
            if process.isRunning { process.terminate() }
        }
    }

    private static func failure(_ message: String) -> NSError {
        NSError(domain: "MindMap", code: 1, userInfo: [NSLocalizedDescriptionKey: message])
    }
}
