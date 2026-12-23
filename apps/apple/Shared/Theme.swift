import SwiftUI

/// Download has the accent colour of the system. What is sent has another one, which can be told from
/// all of them with any kind of colour blindness.
enum Theme {
    static let received = Color.accentColor

    static func sent(in scheme: ColorScheme) -> Color {
        if isAccentLikeOrange {
            scheme == .dark ? Color(red: 0.3, green: 0.59, blue: 0.92) : Color(red: 0, green: 0.35, blue: 0.75)
        } else {
            scheme == .dark ? Color(red: 0.88, green: 0.5, blue: 0.17) : Color(red: 0.75, green: 0.32, blue: 0)
        }
    }

    #if os(macOS)
        /// To red-green colour-blind eyes, that includes green.
        private static var isAccentLikeOrange: Bool {
            guard let accent = NSColor.controlAccentColor.usingColorSpace(.deviceRGB) else { return false }
            return accent.saturationComponent > 0.2 && (accent.hueComponent < 0.45 || accent.hueComponent > 0.85)
        }
    #else
        private static let isAccentLikeOrange = false
    #endif

    /// A neutral ground that still can be seen when more contrast is asked for.
    static func track(_ contrast: ColorSchemeContrast) -> Color {
        Color.primary.opacity(contrast == .increased ? 0.25 : 0.12)
    }
}

extension View {
    /// UI tests ask for dark colours this way: launch arguments of the system have no effect.
    func followsAppearanceOfTests() -> some View {
        preferredColorScheme(UserDefaults.standard.string(forKey: "LDMAppearance") == "dark" ? .dark : nil)
    }

    /// A bar at the top that belongs to the content below it.
    @ViewBuilder
    func topBar(@ViewBuilder _ content: () -> some View) -> some View {
        if #available(macOS 26, iOS 26, *) {
            safeAreaBar(edge: .top, spacing: 0) { content() }
        } else {
            safeAreaInset(edge: .top, spacing: 0) { content().background(.bar) }
        }
    }

    @ViewBuilder
    func bottomBar(@ViewBuilder _ content: () -> some View) -> some View {
        if #available(macOS 26, iOS 26, *) {
            safeAreaBar(edge: .bottom, spacing: 0) { content() }
        } else {
            safeAreaInset(edge: .bottom, spacing: 0) { content().background(.bar) }
        }
    }

    /// Floats above the content.
    @ViewBuilder
    func floating() -> some View {
        if #available(macOS 26, iOS 26, *) {
            glassEffect(.regular, in: .capsule)
        } else {
            background(.regularMaterial, in: .capsule).shadow(radius: 8, y: 2)
        }
    }
}

extension View {
    /// Older versions of iOS write headers in small capitals.
    func plainHeaders() -> some View {
        textCase(nil).headerProminence(.increased)
    }
}

extension Optional {
    /// For bindings that show something as long as there is a value.
    var isPresent: Bool {
        get { self != nil }
        set { if !newValue { self = nil } }
    }
}
