// Minimal AppKit desktop fixture for macOS CUA qualification.
// It owns only its own window and mutates only its own controls; it never
// activates, types into or reads any other application.
import AppKit
import CoreGraphics
import Foundation

final class FixtureDelegate: NSObject, NSApplicationDelegate {
    var window: NSWindow!
    var editor: NSTextField!
    var button: NSButton!
    var clicks = 0

    func applicationDidFinishLaunching(_ notification: Notification) {
        let content = NSView(frame: NSRect(x: 0, y: 0, width: 480, height: 240))
        window = NSWindow(
            contentRect: NSRect(x: 180, y: 180, width: 480, height: 240),
            styleMask: [.titled, .closable, .miniaturizable],
            backing: .buffered,
            defer: false
        )
        window.title = "Goble CUA Desktop Fixture"
        window.contentView = content

        editor = NSTextField(frame: NSRect(x: 20, y: 150, width: 440, height: 28))
        editor.stringValue = ""
        editor.placeholderString = "fixture editor"
        editor.setAccessibilityIdentifier("editor")
        editor.setAccessibilityLabel("CUA test text")
        content.addSubview(editor)

        button = NSButton(title: "Record click", target: self, action: #selector(recordClick))
        button.frame = NSRect(x: 20, y: 100, width: 180, height: 34)
        button.setAccessibilityIdentifier("submit")
        button.setAccessibilityLabel("Record click")
        content.addSubview(button)

        let status = NSTextField(labelWithString: "CUA fixture ready")
        status.frame = NSRect(x: 20, y: 60, width: 440, height: 22)
        status.setAccessibilityIdentifier("status")
        content.addSubview(status)

        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) {
            self.writeState()
            self.startCommandLoop()
        }
    }

    @objc func recordClick() {
        clicks += 1
    }

    private func inspect() -> [String: Any] {
        let cursor = CGEvent(source: nil)?.location ?? .zero
        return [
            "pid": ProcessInfo.processInfo.processIdentifier,
            "clicks": clicks,
            "text": editor.stringValue,
            "cursor": ["x": cursor.x, "y": cursor.y],
            "windowTitle": window.title,
            "windowNumber": window.windowNumber,
        ]
    }

    private func writeState() {
        let data = try! JSONSerialization.data(withJSONObject: inspect(), options: [.sortedKeys])
        FileHandle.standardOutput.write(data)
        FileHandle.standardOutput.write(Data([0x0a]))
    }

    private func onMain<T>(_ work: @escaping () -> T) -> T {
        if Thread.isMainThread { return work() }
        return DispatchQueue.main.sync(execute: work)
    }

    private func startCommandLoop() {
        DispatchQueue.global(qos: .userInitiated).async {
            while let line = readLine() {
                let command = line.trimmingCharacters(in: .whitespacesAndNewlines)
                switch command {
                case "inspect":
                    self.onMain { self.writeState() }
                case "focus":
                    self.onMain {
                        NSApp.activate(ignoringOtherApps: true)
                        self.window.makeKeyAndOrderFront(nil)
                        self.editor.focusRingType = .default
                        self.writeState()
                    }
                case "close":
                    DispatchQueue.main.async { NSApp.terminate(nil) }
                    return
                default:
                    FileHandle.standardError.write(Data("unknown fixture command: \(command)\n".utf8))
                    self.onMain { self.writeState() }
                }
            }
            DispatchQueue.main.async { NSApp.terminate(nil) }
        }
    }
}

let app = NSApplication.shared
app.setActivationPolicy(.regular)
let delegate = FixtureDelegate()
app.delegate = delegate
app.run()
