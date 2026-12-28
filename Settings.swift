import AppKit
import SwiftUI
private typealias PreferenceState<Value> = SwiftUI.State<Value>

@MainActor final class Settings: NSObject, NSWindowDelegate {
    private let defaults: UserDefaults
    private var window: NSWindow?

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        super.init()
        defaults.register(defaults: [
            "theme": "System", "readingSize": 100, "trackpadPanSpeed": 100, "autoTidy": false, "foldMinutes": 2,
            "provider": "OpenRouter", "model": "deepseek/deepseek-v4-flash",
            "sameQuestions": true, "questions": promptNames, "followQuestions": promptNames
        ])
    }

    func install() {
        guard let menu = NSApp.mainMenu?.items.first?.submenu,
              !menu.items.contains(where: { $0.target === self }) else { return }
        let item = menu.insertItem(withTitle: "Settings…", action: #selector(show), keyEquivalent: ",", at: 0)
        item.target = self
        menu.insertItem(.separator(), at: 1)
    }

    @objc func show() {
        if let window {
            window.makeKeyAndOrderFront(nil)
            return
        }
        let panel = NSWindow(contentViewController: NSHostingController(
            rootView: Preferences(defaults: defaults).defaultAppStorage(defaults)))
        panel.title = "Settings"
        panel.styleMask = [.titled, .closable, .miniaturizable]
        panel.isReleasedWhenClosed = false
        panel.delegate = self
        panel.center()
        window = panel
        panel.makeKeyAndOrderFront(nil)
    }

    func windowWillClose(_ notification: Notification) {
        window = nil
    }
}

private let promptNames = ["Explain", "ELI5", "Go deeper"]

private struct Preferences: View {
    let defaults: UserDefaults
    @AppStorage("theme") private var theme = "System"
    @AppStorage("readingSize") private var size = 100
    @AppStorage("trackpadPanSpeed") private var panSpeed = 100
    @AppStorage("autoTidy") private var tidy = false
    @AppStorage("foldMinutes") private var minutes = 2
    @AppStorage("sameQuestions") private var same = true
    @AppStorage("provider") private var provider = "OpenRouter"
    @AppStorage("model") private var model = "deepseek/deepseek-v4-flash"

    private func live<T>(_ value: Binding<T>) -> Binding<T> {
        Binding(get: { value.wrappedValue }, set: {
            value.wrappedValue = $0
            applyPreferences()
        })
    }

    var body: some View {
        Form {
            Section("Appearance") {
                Picker("Theme", selection: live($theme)) {
                    ForEach(["System", "Light", "Dark"], id: \.self) { Text($0) }
                }.pickerStyle(.segmented)
                Stepper("Reading size     \(size)%", value: live($size), in: 50...250, step: 5)
            }
            Section("Canvas") {
                Slider(value: Binding(get: { Double(panSpeed) }, set: { panSpeed = Int($0) }), in: 50...300, step: 10) {
                    Text("Trackpad pan speed     \(panSpeed)%")
                }
                    .help("Adjust two-finger canvas movement without changing scrolling inside cards.")
                Toggle("Tidy the canvas automatically", isOn: live($tidy))
                Stepper("Fold after \(minutes) \(minutes == 1 ? "minute" : "minutes")",
                        value: live($minutes), in: 1...60)
            }
            Section("Quick questions") {
                PromptFields(key: "questions", defaults: defaults)
                Toggle("Use the same questions for follow-ups", isOn: live($same))
                if !same {
                    Text("Follow-up questions").font(.headline)
                    PromptFields(key: "followQuestions", defaults: defaults)
                }
            }
            Section("Model") {
                Picker("Provider", selection: live($provider)) {
                    ForEach(["OpenRouter", "Claude Code", "Codex"], id: \.self) { Text($0) }
                }
                if provider == "OpenRouter" {
                    TextField("Model", text: live($model))
                    KeyEditor()
                } else {
                    Text("Uses your local \(provider) sign-in. Answers appear when the request finishes.")
                        .foregroundStyle(.secondary)
                }
            }
        }
        .formStyle(.grouped)
        .scrollContentBackground(.hidden)
        .background(Color(nsColor:canvasColor))
        .tint(Color(nsColor:blue))
        .toggleStyle(.switch)
        .frame(width: 520, height: 660)
    }
}

private struct PromptFields: View {
    let key: String
    let defaults: UserDefaults
    @PreferenceState private var prompts = promptNames

    var body: some View {
        ForEach(promptNames.indices, id: \.self) { index in
            TextField(promptNames[index], text: Binding(get: { prompts[index] }, set: {
                prompts[index] = $0
                defaults.set(prompts, forKey: key)
                applyPreferences()
            }))
        }
        .onAppear {
            if let saved = defaults.stringArray(forKey: key), saved.count == 3 {
                prompts = saved
            }
        }
    }
}

private struct KeyEditor: View {
    @PreferenceState private var draft = ""
    @PreferenceState private var remember = Router.sessionKey == nil
    @PreferenceState private var status = ""

    var body: some View {
        SecureField("API key", text: $draft, prompt: Text("Enter a new OpenRouter key"))
            .onSubmit { save() }
        Toggle("Remember new key in Keychain", isOn: $remember)
        HStack {
            Button("Remove key", role: .destructive) {
                do {
                    try removeStoredKey()
                    Router.sessionKey = nil
                    draft = ""
                    status = "Key removed."
                    applyPreferences()
                } catch {
                    status = "Could not remove the key."
                }
            }
            Spacer()
            Text(status).font(.caption).foregroundStyle(.secondary)
            Button("Save key") { save() }.disabled(trimmed.isEmpty)
        }
    }

    private var trimmed: String { draft.trimmingCharacters(in: .whitespacesAndNewlines) }

    private func removeStoredKey() throws {
        do { try Router.remove() }
        catch let error as NSError where error.domain == NSOSStatusErrorDomain && error.code == -25300 {}
    }

    private func save() {
        guard !trimmed.isEmpty else { return }
        do {
            if remember {
                try Router.store(trimmed)
                Router.sessionKey = nil
            } else {
                try removeStoredKey()
                Router.sessionKey = trimmed
            }
            draft = ""
            status = remember ? "Saved in Keychain." : "Saved until quit."
            applyPreferences()
        } catch {
            status = "Could not save the key."
        }
    }
}
