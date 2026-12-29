import LdmKit
import SwiftUI

/// Where files of a kind go, and which ones belong to it.
struct CategorySettings: View {
    @Bindable var editor: SettingsEditor
    @State private var edited: CategoryFields?

    var body: some View {
        Section {
            Toggle(isOn: $editor.sortsIntoFolders) {
                Text("Sort into folders")
                Text("Each category has its own, unless you choose another folder for a download")
            }
            ForEach(editor.categories) { category in
                Button {
                    edited = CategoryFields(category)
                } label: {
                    CategoryRow(category: category, showsFolder: editor.sortsIntoFolders)
                }
                .buttonStyle(.plain)
                .contextMenu {
                    Button("Edit…", systemImage: "pencil") { edited = CategoryFields(category) }
                    Button("Remove", systemImage: "trash", role: .destructive) { editor.removeCategory(category.id) }
                }
            }
            .onMove(perform: editor.moveCategories)
            HStack {
                Button("Add Category…") { edited = CategoryFields() }.disabled(!editor.canAddCategory)
                if !editor.hasUsualCategories {
                    Spacer()
                    Button("Restore Defaults", action: editor.restoreCategories)
                }
            }
            #if os(iOS)
                // Otherwise a tap anywhere in the row presses both.
                .buttonStyle(.borderless)
            #endif
        } header: {
            Text("Categories")
        } footer: {
            Text("A file belongs to the first category that has the ending of its name")
        }
        .sheet(item: $edited) { fields in
            #if os(macOS)
                CategoryView(fields: fields, editor: editor)
                    .frame(width: 440)
                    .fixedSize(horizontal: false, vertical: true)
            #else
                NavigationStack {
                    CategoryView(fields: fields, editor: editor).navigationBarTitleDisplayMode(.inline)
                }
            #endif
        }
    }
}

private struct CategoryRow: View {
    let category: FileCategory
    let showsFolder: Bool

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: category.symbol).foregroundStyle(.secondary).frame(width: 24).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(category.name)
                Text(showsFolder ? "“\(category.folder)” · \(category.summary)" : category.summary)
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .lineLimit(2)
            }
            Spacer(minLength: 8)
            Image(systemName: "chevron.forward")
                .font(.caption.weight(.semibold))
                .foregroundStyle(.tertiary)
                .accessibilityHidden(true)
        }
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
    }
}

struct CategoryView: View {
    @State var fields: CategoryFields
    let editor: SettingsEditor
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        QuestionForm(
            title: fields.isNew ? "New Category" : "Category", confirm: "Save", canConfirm: fields.category != nil
        ) { () async throws(EngineError) in
            if let category = fields.category { editor.save(category) }
        } fields: {
            Section {
                TextField("Name", text: $fields.name)
                TextField("Folder", text: $fields.folder, prompt: Text(fields.name.isEmpty ? "Optional" : fields.name))
                    .linkField()
            } footer: {
                #if os(macOS)
                    Text("In the download folder, or anywhere with a full path such as “/Volumes/Films”")
                #else
                    Text("In the folder of this app")
                #endif
            }
            Section {
                TextField("Endings", text: $fields.extensions, prompt: Text(verbatim: "mp4 mkv"), axis: .vertical)
                    .labelsHidden()
                    .lineLimit(2...5)
                    .linkField()
            } header: {
                Text("Endings of file names")
            }
            if !fields.isNew {
                Section {
                    Button("Remove Category", role: .destructive) {
                        editor.removeCategory(fields.id)
                        dismiss()
                    }
                }
            }
        }
    }
}
