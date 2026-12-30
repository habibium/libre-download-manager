import AppKit

/// A dialog hangs below the title bar of its window and grows down, on a small screen until its buttons are out of reach.
@MainActor
enum SheetHeight {
    /// For the title bar above the dialog and its buttons at the bottom.
    private static let rest: CGFloat = 120
    private static let least: CGFloat = 300

    static func atMost(_ wish: CGFloat) -> CGFloat {
        guard let screen = NSApplication.shared.mainWindow?.screen ?? NSScreen.main else { return wish }
        return min(wish, max(screen.visibleFrame.height - rest, least))
    }
}
