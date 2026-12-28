import LdmKit
import SwiftUI

/// A line with a check mark that can be hit anywhere. Lighter than a toggle, because there may be thousands.
struct CheckRow<Detail: View>: View {
    let title: String
    var symbol: String?
    var help: String?
    let isOn: Bool
    let toggle: @MainActor () -> Void
    @ViewBuilder let detail: Detail
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        let isLarge = typeSize.isAccessibilitySize
        let layout = isLarge ? AnyLayout(VStackLayout(alignment: .leading)) : AnyLayout(HStackLayout(spacing: 8))
        Button(action: toggle) {
            HStack(spacing: 8) {
                Image(systemName: isOn ? "checkmark.square.fill" : "square")
                    .foregroundStyle(isOn ? Theme.received : Color.secondary)
                if let symbol, !isLarge { Image(systemName: symbol).foregroundStyle(.secondary).frame(width: 20) }
                layout {
                    Text(title).lineLimit(isLarge ? 3 : 1).truncationMode(.middle)
                    if !isLarge { Spacer(minLength: 8) }
                    detail.font(.caption).monospacedDigit().foregroundStyle(.secondary).lineLimit(1)
                }
                if isLarge { Spacer(minLength: 0) }
            }
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .help(help ?? title)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(title)
        .accessibilityValue(isOn ? "Selected" : "Not selected")
        .accessibilityAddTraits(.isToggle)
    }
}

/// Rows in a form that scroll by themselves and exist only while they are visible.
struct LongRows<Rows: View>: View {
    let count: Int
    var most = 220.0
    @ViewBuilder let rows: Rows
    @ScaledMetric(relativeTo: .body) private var height = 24.0

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                rows.frame(minHeight: height)
            }
            .padding(.trailing, 4)
        }
        .frame(height: min(Double(count) * height, most))
    }
}

/// For everything that is visible at once.
struct ChooseAllButtons: View {
    let choose: @MainActor (Bool) -> Void

    var body: some View {
        HStack(spacing: 12) {
            Button("All") { choose(true) }.accessibilityLabel("Select all")
            Button("None") { choose(false) }.accessibilityLabel("Select none")
        }
        .buttonStyle(.borderless)
    }
}

/// Asks whether to download again what is in the list.
struct KnownLinksAlert: ViewModifier {
    @Bindable var adder: Adder

    func body(content: Content) -> some View {
        content.alert(
            adder.question?.title ?? "", isPresented: $adder.question.isPresent, presenting: adder.question
        ) { question in
            Button(question.again) { adder.answer(again: true) }
            Button(question.skip, role: .cancel) { adder.answer(again: false) }
        } message: { question in
            Text(question.message)
        }
    }
}
