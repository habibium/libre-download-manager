import LdmKit
import SwiftUI

/// What the text stands for, below the field in which it is typed.
struct LinkRows: View {
    let form: AddForm
    @State private var showsLinks = false

    var body: some View {
        if let summary = form.linkSummary {
            DisclosureGroup(summary, isExpanded: $showsLinks) {
                LongRows(count: form.settledLinks.count, most: 160) {
                    ForEach(Array(form.settledLinks.enumerated()), id: \.offset) { _, link in
                        Text(Links.withoutPassword(link.url))
                            .font(.callout)
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                            .truncationMode(.middle)
                            .help(Links.withoutPassword(link.url))
                    }
                }
            }
        }
        if let hint = form.linkHint {
            Text(hint).font(.callout).foregroundStyle(.secondary)
        }
        if form.canLookForVideo {
            Button("Look for a Video", systemImage: "film", action: form.lookForVideo)
        }
    }
}
