import LdmKit
import SwiftUI

extension View {
    /// Shows the model's questions and error messages.
    func alerts(of model: DownloadsModel) -> some View {
        modifier(ModelAlerts(model: model))
    }
}

private struct ModelAlerts: ViewModifier {
    @Bindable var model: DownloadsModel

    func body(content: Content) -> some View {
        content
            .alert(
                model.confirmation?.title ?? "", isPresented: $model.confirmation.isPresent,
                presenting: model.confirmation
            ) { confirmation in
                Button(confirmation.goOn, role: .destructive, action: confirmation.run)
                Button(confirmation.keep, role: .cancel) {}
            } message: { confirmation in
                Text(confirmation.message)
            }
            .alert(model.notice ?? "", isPresented: $model.notice.isPresent) {
                Button("OK") {}
            }
    }
}

extension Optional {
    /// For bindings that show something as long as there is a value.
    var isPresent: Bool {
        get { self != nil }
        set { if !newValue { self = nil } }
    }
}
