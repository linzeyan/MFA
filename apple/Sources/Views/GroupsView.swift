import SwiftUI

/// Managing the groups themselves: their order, names, and deleting them.
///
/// Deleting a group never deletes an account; they list as ungrouped.
struct GroupsView: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.dismiss) private var dismiss

    @State private var naming: GroupNaming?
    @State private var pendingDeletion: GroupView?

    var body: some View {
        NavigationStack {
            Group {
                if model.groups.isEmpty {
                    emptyState
                } else {
                    list
                }
            }
            .navigationTitle("Groups")
            .toolbar {
                ToolbarItem(placement: .primaryAction) {
                    Button { naming = .new(moving: nil) } label: {
                        Label("New group", systemImage: "plus")
                    }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
        .sheet(item: $naming) { GroupNameView(naming: $0) }
        .modifier(GroupDeletion(group: $pendingDeletion))
        #if os(macOS)
        .frame(width: 420, height: 460)
        #endif
    }

    private var list: some View {
        List {
            Section {
                Picker("Order groups", selection: Binding(
                    get: { model.preferences()?.groupSort ?? .manual },
                    set: { model.setGroupOrder($0) }
                )) {
                    Text("As I arranged them").tag(GroupSortMode.manual)
                    Text("By name").tag(GroupSortMode.nameAsc)
                }
                .pickerStyle(.segmented)
                .labelsHidden()
            } header: {
                Text("Order groups")
            }

            Section {
                ForEach(model.groups, id: \.id) { group in
                    Button { naming = .rename(group) } label: {
                        HStack {
                            Text(group.name)
                                .foregroundStyle(.primary)
                                .lineLimit(1)
                            Spacer(minLength: 8)
                            Text(group.count, format: .number)
                                .monospacedDigit()
                                .foregroundStyle(.secondary)
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(Text("\(group.name), \(group.count) accounts"))
                    .accessibilityHint(Text("Rename group"))
                    .swipeActions {
                        Button("Delete", role: .destructive) { pendingDeletion = group }
                    }
                    .contextMenu {
                        Button("Rename…") { naming = .rename(group) }
                        Divider()
                        Button("Delete group…", role: .destructive) { pendingDeletion = group }
                    }
                }
                .onMove(perform: reorder)
            }
        }
    }

    /// Only in manual order: under "By name" a drop position means nothing.
    /// `assumeIsolated` for the same reason as `AccountListView.reorder`.
    private var reorder: ((IndexSet, Int) -> Void)? {
        guard model.preferences()?.groupSort == .manual else { return nil }
        return { source, destination in
            MainActor.assumeIsolated { model.moveGroups(from: source, to: destination) }
        }
    }

    private var emptyState: some View {
        ContentUnavailableView {
            Label("No groups yet", systemImage: "folder")
        } description: {
            Text("Groups keep accounts you rarely use folded out of the way.")
        } actions: {
            Button("New group") { naming = .new(moving: nil) }
                .buttonStyle(.borderedProminent)
        }
    }
}

/// What the name sheet is for.
enum GroupNaming: Identifiable {
    /// Creates a group, and moves this account into it if there is one.
    case new(moving: String?)
    case rename(GroupView)

    var id: String {
        switch self {
        case let .new(moving): "new:\(moving ?? "")"
        case let .rename(group): group.id
        }
    }
}

/// Asking for a group's name.
///
/// A sheet rather than an alert with a text field: a taken name has to be
/// shown under the field, and an alert has nowhere to put it.
struct GroupNameView: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.dismiss) private var dismiss

    let naming: GroupNaming
    @State private var name: String
    @State private var problem: String?
    @FocusState private var isFocused: Bool

    init(naming: GroupNaming) {
        self.naming = naming
        if case let .rename(group) = naming {
            _name = State(initialValue: group.name)
        } else {
            _name = State(initialValue: "")
        }
    }

    private var trimmed: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("Group name", text: $name)
                        .focused($isFocused)
                        .onSubmit(save)
                        .onChange(of: name) { _, _ in problem = nil }
                } footer: {
                    if let problem {
                        Text(problem).foregroundStyle(.red)
                    }
                }
            }
            .formStyle(.grouped)
            .navigationTitle(title)
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save", action: save)
                        .disabled(trimmed.isEmpty)
                }
            }
            .onAppear { isFocused = true }
        }
        #if os(iOS)
        .presentationDetents([.medium])
        #else
        .frame(width: 360)
        #endif
    }

    private var title: LocalizedStringKey {
        if case .rename = naming { "Rename group" } else { "New group" }
    }

    private func save() {
        guard !trimmed.isEmpty else { return }
        do {
            switch naming {
            case let .new(moving):
                let id = try model.addGroup(name: trimmed)
                if let moving, let id { model.moveToGroup(id: moving, groupId: id) }
            case let .rename(group):
                if trimmed != group.name { try model.renameGroup(id: group.id, name: trimmed) }
            }
            dismiss()
        } catch let MfaError.Failed(kind, _) where kind == .badGroupName {
            // The field is never empty by here, so the core's only remaining
            // objection is a name that is already taken.
            report(localized("There’s already a group called “\(trimmed)”."))
        } catch {
            report(localized("Could not save the group"))
        }
    }

    private func report(_ message: String) {
        problem = message
        AccessibilityNotification.Announcement(message).post()
    }
}

/// A group's section header in the account list. The whole row toggles.
struct GroupHeader: View {
    let group: GroupView
    let isExpanded: Bool
    /// False while searching: every matching section is shown open.
    let isToggleable: Bool
    let toggle: () -> Void

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        if isToggleable {
            Button(action: toggle) { content }
                .buttonStyle(.plain)
                .accessibilityLabel(label)
                .accessibilityValue(isExpanded ? Text("Expanded") : Text("Collapsed"))
                .accessibilityAddTraits(.isHeader)
        } else {
            content
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(label)
                .accessibilityAddTraits(.isHeader)
        }
    }

    private var label: Text { Text("\(group.name), \(group.count) accounts") }

    private var content: some View {
        HStack(spacing: 8) {
            if isToggleable {
                Image(systemName: "chevron.right")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(.secondary)
                    .rotationEffect(.degrees(isExpanded ? 90 : 0))
                    .animation(reduceMotion ? nil : .easeOut(duration: 0.2), value: isExpanded)
                    .frame(width: 14)
            }
            // `Color.primary`, not `.primary`: a section header resolves the
            // hierarchical `.primary` to its own grey.
            Text(group.name)
                .font(.headline)
                .foregroundStyle(Color.primary)
                .lineLimit(1)
                .truncationMode(.tail)
            Spacer(minLength: 8)
            Text(group.count, format: .number)
                .monospacedDigit()
                .foregroundStyle(.secondary)
                .layoutPriority(1)
        }
        .textCase(nil)
        .frame(minHeight: 44)
        .contentShape(Rectangle())
    }
}

/// The confirmation before a group goes. Its accounts stay.
struct GroupDeletion: ViewModifier {
    @EnvironmentObject private var model: AppModel
    @Binding var group: GroupView?

    func body(content: Content) -> some View {
        content.confirmationDialog(
            "Delete “\(group?.name ?? "")”?",
            isPresented: Binding(get: { group != nil }, set: { if !$0 { group = nil } }),
            titleVisibility: .visible
        ) {
            Button("Delete group", role: .destructive) {
                if let group { model.deleteGroup(id: group.id) }
                group = nil
            }
        } message: {
            if let count = group?.count, count > 0 {
                Text("Its \(count) accounts stay, listed outside any group.")
            } else {
                Text("This group is empty.")
            }
        }
    }
}

/// Which groups are folded, on this device only: it is a way of looking at
/// the list, not part of it, so it stays out of the vault and does not sync.
enum CollapsedGroups {
    private static let key = "collapsed-groups"

    static func load() -> Set<String> {
        Set(UserDefaults.standard.stringArray(forKey: key) ?? [])
    }

    static func save(_ ids: Set<String>) {
        UserDefaults.standard.set(ids.sorted(), forKey: key)
    }
}

/// "No group" and then every group, for the add and edit sheets.
struct GroupPicker: View {
    @EnvironmentObject private var model: AppModel
    @Binding var selection: String?

    var body: some View {
        Picker("Group", selection: $selection) {
            Text("No group").tag(String?.none)
            ForEach(model.groups, id: \.id) { Text($0.name).tag(Optional($0.id)) }
        }
    }
}
