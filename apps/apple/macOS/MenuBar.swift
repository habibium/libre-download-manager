import LdmKit
import SwiftUI

/// Off unless somebody wants it: the speed, and what is needed without the window.
struct MenuBarLabel: View {
    let app: AppModel

    var body: some View {
        let speed = app.downloads.list.isBusy ? app.downloads.statistics.speed : 0
        HStack(spacing: 4) {
            Image(systemName: app.downloads.status.isSlow ? "tortoise" : "arrow.down.circle")
            if speed > 0 { Text(Format.speed(speed)).monospacedDigit() }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Libre Download Manager")
        .accessibilityValue(speed > 0 ? Format.speed(speed) : "Nothing is running")
    }
}

struct MenuBarItems: View {
    let app: AppModel
    @Environment(\.openWindow) private var openWindow

    private var downloads: DownloadsModel { app.downloads }

    var body: some View {
        let summary = downloads.workload.summary(speed: 0)
        Text(downloads.connection == .connected ? summary.isEmpty ? "Nothing is running" : summary : "Not connected")
        Divider()
        Button("Open", action: open)
        Button("Add Download…") {
            open()
            downloads.open()
        }
        .disabled(downloads.connection != .connected)
        Divider()
        Button("Pause All", action: downloads.pauseAll).disabled(!downloads.list.canPauseAny)
        Button("Resume All", action: downloads.resumeAll).disabled(!downloads.list.canResumeAny)
        PlanItems(downloads: downloads).disabled(downloads.connection != .connected)
        Divider()
        Button("Quit") { NSApp.terminate(nil) }
    }

    private func open() {
        openWindow(id: "main")
        NSApp.activate()
    }
}
