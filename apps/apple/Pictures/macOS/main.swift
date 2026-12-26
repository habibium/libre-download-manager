import AppKit
import LdmKit
import SwiftUI

/// Draws the real views of the Mac app into files, without a window on the screen: scripts/pictures.sh.
/// Never starts `AppModel` itself, which would register this program with the browsers.
@MainActor
final class Studio {
    /// Looks like the active window although nobody sees it.
    private final class Window: NSWindow {
        override var isKeyWindow: Bool { true }
        override var isMainWindow: Bool { true }
        override func constrainFrameRect(_ frame: NSRect, to screen: NSScreen?) -> NSRect { frame }
    }

    private let folder: URL
    private var windows: [(name: String, window: NSWindow)] = []
    private(set) var failures = 0

    init(folder: URL) {
        self.folder = folder
    }

    /// In light and dark. Without a height it is the one of the content.
    func add(
        _ name: String, width: Double, height: Double? = nil, title: String = "", _ view: @MainActor () -> some View
    ) {
        for look in [NSAppearance.Name.aqua, .darkAqua] {
            let host = NSHostingController(rootView: view().environment(\.controlActiveState, .key))
            host.sceneBridgingOptions = .all
            let window = Window(
                contentRect: NSRect(x: 0, y: 0, width: width, height: height ?? 100),
                styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView], backing: .buffered,
                defer: false)
            window.isReleasedWhenClosed = false
            window.appearance = NSAppearance(named: look)
            window.contentViewController = host
            window.title = title
            window.setContentSize(NSSize(width: width, height: height ?? 100))
            windows.append(("mac-\(look == .aqua ? "light" : "dark")-\(name)", window))
        }
    }

    func wait(_ seconds: Double) {
        let end = Date.now + seconds
        while Date.now < end { RunLoop.main.run(mode: .default, before: min(end, .now + 0.05)) }
    }

    func develop() {
        for (name, window) in windows {
            guard let frame = window.contentView?.superview ?? window.contentView else { continue }
            window.layoutIfNeeded()
            guard let bitmap = frame.bitmapImageRepForCachingDisplay(in: frame.bounds) else { continue }
            window.effectiveAppearance.performAsCurrentDrawingAppearance {
                frame.cacheDisplay(in: frame.bounds, to: bitmap)
            }
            do {
                let file = folder.appending(path: "\(name).png")
                try bitmap.representation(using: .png, properties: [:])?.write(to: file)
            } catch {
                print("\(name): \(error.localizedDescription)")
                failures += 1
            }
        }
        for (_, window) in windows { window.close() }
        windows = []
    }
}

/// Colours what only an active app shows in colour.
private final class ActiveApplication: NSApplication {
    override var isActive: Bool { true }
}

/// Nothing is written to the preferences of whoever draws.
private final class ForgetfulDefaults: UserDefaults, @unchecked Sendable {
    private var values: [String: Any] = [:]

    override func object(forKey key: String) -> Any? { values[key] }
    override func string(forKey key: String) -> String? { values[key] as? String }
    override func bool(forKey key: String) -> Bool { values[key] as? Bool ?? false }
    override func set(_ value: Any?, forKey key: String) { values[key] = value }
    override func set(_ value: Bool, forKey key: String) { values[key] = value }
    override func set(_ value: Int, forKey key: String) { values[key] = value }
}

guard CommandLine.arguments.count == 3, ProcessInfo.processInfo.environment["LDM_STATE_DIR"] != nil else {
    print("usage: LDM_STATE_DIR=… macOSPictures everyday|empty FOLDER, with ldm-demo running there")
    exit(2)
}
let scene = CommandLine.arguments[1]
let studio = Studio(folder: URL(filePath: CommandLine.arguments[2], directoryHint: .isDirectory))
ActiveApplication.shared.setActivationPolicy(.prohibited)

let app = AppModel(memory: ForgetfulDefaults())
app.engine.start { app.downloads.receive($0) }
for _ in 0..<100 where app.downloads.settings == nil { studio.wait(0.1) }
guard let settings = app.downloads.settings else {
    print("The engine does not answer")
    exit(1)
}
let scenes = Scenes(app: app, settings: settings, studio: studio)
if scene == "empty" { scenes.takeEmpty() } else { scenes.takeEveryday() }
exit(studio.failures == 0 ? 0 : 1)
