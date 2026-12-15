import SwiftUI

/// The main screen: every account, its code, and how long that code has left.
struct AccountListView: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var isAdding = false
    @State private var isShowingSettings = false
    @State private var isManagingGroups = false
    @State private var editing: AccountView?
    @State private var sharing: AccountView?
    @State private var pendingDeletion: AccountView?
    @State private var pendingGroupDeletion: GroupView?
    @State private var naming: GroupNaming?
    @State private var collapsed = CollapsedGroups.load()

    var body: some View {
        NavigationStack {
            Group {
                if model.accounts.isEmpty {
                    emptyState
                } else {
                    list
                }
            }
            .navigationTitle("MFA")
            .searchable(text: $model.query, prompt: "Search")
            .onChange(of: model.query) { _, _ in model.queryChanged() }
            .toolbar { toolbar }
            .safeAreaInset(edge: .bottom) { statusBar }
        }
        .sheet(isPresented: $isAdding) { AddAccountView() }
        .sheet(isPresented: $isShowingSettings) {
            #if os(iOS)
            NavigationStack { SettingsView() }
            #else
            SettingsView().frame(width: 460)
            #endif
        }
        .sheet(item: $editing) { EditAccountView(account: $0) }
        .sheet(isPresented: $isManagingGroups) { GroupsView() }
        .sheet(item: $naming) { GroupNameView(naming: $0) }
        .modifier(GroupDeletion(group: $pendingGroupDeletion))
        #if DEBUG
        .task {
            if StoreDemo.screen?.hasPrefix("groups") == true,
               let home = model.groups.first(where: { $0.name == StoreDemo.collapsedGroup })
            {
                collapsed = [home.id]
            }
            try? await Task.sleep(for: .seconds(1.5))
            switch StoreDemo.screen {
            case "edit": editing = model.accounts.first
            case "settings": isShowingSettings = true
            case "groups-manage": isManagingGroups = true
            case "groups-rename": naming = model.groups.first.map(GroupNaming.rename)
            default: break
            }
        }
        #endif
        .sheet(item: $sharing) { ShowQRView(account: $0) }
        .confirmationDialog(
            "Delete “\(pendingDeletion?.displayName ?? "")”?",
            isPresented: Binding(get: { pendingDeletion != nil },
                                 set: { if !$0 { pendingDeletion = nil } }),
            titleVisibility: .visible
        ) {
            Button("Delete", role: .destructive) {
                if let account = pendingDeletion { model.delete(id: account.id) }
                pendingDeletion = nil
            }
        } message: {
            Text("""
            You will not be able to sign in to this account with MFA again \
            unless you add it back. Check you can still get in another way first.
            """)
        }
    }

    /// The core already returns the accounts in display order, ungrouped
    /// first; this only cuts that list at the group boundaries.
    private var list: some View {
        let bySection = Dictionary(grouping: model.accounts, by: \.groupId)
        return List {
            if let ungrouped = bySection[String?.none] {
                Section {
                    rows(ungrouped, in: nil, isManual: model.preferences()?.sort == .manual)
                }
            }
            ForEach(model.groups, id: \.id) { group in
                let accounts = bySection[group.id] ?? []
                if !isSearching || !accounts.isEmpty {
                    section(group, accounts: accounts)
                }
            }
        }
        #if os(iOS)
        .listStyle(.insetGrouped)
        // A collapsed group is a header with nothing under it; the default
        // spacing left a screen of them mostly gaps.
        .listSectionSpacing(.compact)
        #endif
    }

    private func section(_ group: GroupView, accounts: [AccountView]) -> some View {
        let isExpanded = isSearching || !collapsed.contains(group.id)
        return Section {
            if isExpanded {
                if accounts.isEmpty {
                    Text("No accounts in this group")
                        .foregroundStyle(.secondary)
                } else {
                    rows(accounts, in: group.id, isManual: group.sort == .manual)
                }
            }
        } header: {
            GroupHeader(group: group, isExpanded: isExpanded,
                        isToggleable: !isSearching) { toggle(group.id) }
                .contextMenu {
                    Button("Rename…") { naming = .rename(group) }
                    Picker("Sort accounts", selection: Binding(
                        get: { group.sort },
                        set: { model.setGroupSort(id: group.id, sort: $0) }
                    )) {
                        Text("As I arranged them").tag(SortMode.manual)
                        Text("By service name").tag(SortMode.issuerAsc)
                    }
                    .pickerStyle(.menu)
                    Divider()
                    Button("Delete group…", role: .destructive) { pendingGroupDeletion = group }
                }
        }
    }

    private func rows(_ accounts: [AccountView], in groupId: String?, isManual: Bool) -> some View {
        ForEach(accounts, id: \.id) { account in
            AccountRow(account: account) { model.copy(account) }
                .contextMenu {
                    Button("Copy code") { model.copy(account) }
                    Button("Edit…") { editing = account }
                    Button("Show QR code…") { sharing = account }
                    moveToGroupMenu(account)
                    Divider()
                    Button("Delete…", role: .destructive) { pendingDeletion = account }
                }
                .swipeActions(edge: .leading) {
                    Button { editing = account } label: {
                        Label { Text("Edit") } icon: { SwipeIcon(name: "pencil") }
                    }
                    .tint(.blue)
                }
                .swipeActions(edge: .trailing) {
                    Button(role: .destructive) { pendingDeletion = account } label: {
                        Label { Text("Delete") } icon: { SwipeIcon(name: "trash.fill") }
                    }
                }
        }
        .onMove(perform: reorder(accounts.map(\.id), in: groupId, isManual: isManual))
    }

    private func moveToGroupMenu(_ account: AccountView) -> some View {
        Menu("Move to group") {
            Picker("Move to group", selection: Binding(
                get: { account.groupId },
                set: { if $0 != account.groupId { model.moveToGroup(id: account.id, groupId: $0) } }
            )) {
                Text("No group").tag(String?.none)
                ForEach(model.groups, id: \.id) { Text($0.name).tag(Optional($0.id)) }
            }
            .pickerStyle(.inline)
            .labelsHidden()
            Button("New group…") { naming = .new(moving: account.id) }
        }
    }

    /// Dragging only makes sense inside one section, while the list is
    /// unfiltered and that section is in manual order; otherwise the drop
    /// position means nothing, so `onMove` gets nil and the rows stop offering
    /// a grab handle.
    ///
    /// Passing `model.move` straight in does not compile: the model is
    /// `@MainActor`, so the method reference carries that isolation in its type
    /// and will not convert to the plain closure `onMove` wants. SwiftUI only
    /// ever calls this from the main thread, which is what makes assuming the
    /// isolation here true rather than merely convenient.
    private func reorder(_ ids: [String], in groupId: String?,
                         isManual: Bool) -> ((IndexSet, Int) -> Void)? {
        guard isManual, !isSearching else { return nil }
        return { source, destination in
            MainActor.assumeIsolated {
                model.move(inGroup: groupId, ids: ids, from: source, to: destination)
            }
        }
    }

    private var isSearching: Bool {
        !model.query.trimmingCharacters(in: .whitespaces).isEmpty
    }

    /// The rows come and go with the list's own animation; Reduce Motion gets
    /// the change with none.
    private func toggle(_ id: String) {
        let live = Set(model.groups.map(\.id))
        var next = collapsed.intersection(live)
        next.formSymmetricDifference([id])
        if reduceMotion {
            collapsed = next
        } else {
            withAnimation { collapsed = next }
        }
        CollapsedGroups.save(next)
    }

    private var emptyState: some View {
        ContentUnavailableView {
            Label(model.query.isEmpty ? "No accounts yet" : "Nothing matches",
                  systemImage: model.query.isEmpty ? "person.badge.key" : "magnifyingglass")
        } description: {
            Text(model.query.isEmpty
                 ? "Add your first account by scanning the QR code a website shows you."
                 : "Try a different search.")
        } actions: {
            if model.query.isEmpty {
                Button("Add account") { isAdding = true }
                    .buttonStyle(.borderedProminent)
            }
        }
    }

    @ToolbarContentBuilder
    private var toolbar: some ToolbarContent {
        ToolbarItem(placement: .primaryAction) {
            Button { isAdding = true } label: { Label("Add", systemImage: "plus") }
        }
        ToolbarItem(placement: .secondaryAction) {
            Button { Task { await model.syncNow() } } label: {
                Label("Sync", systemImage: "arrow.triangle.2.circlepath")
            }
            .disabled(model.isSyncing || !model.hasSyncKey)
        }
        ToolbarItem(placement: .secondaryAction) {
            Button { isManagingGroups = true } label: { Label("Groups", systemImage: "folder") }
        }
        ToolbarItem(placement: .secondaryAction) {
            Button { isShowingSettings = true } label: { Label("Settings", systemImage: "gear") }
        }
        ToolbarItem(placement: .cancellationAction) {
            Button { model.lock() } label: { Label("Lock", systemImage: "lock") }
        }
    }

    /// A one-line report that gets out of the way by itself.
    @ViewBuilder
    private var statusBar: some View {
        if let status = model.status {
            Text(status)
                .font(.footnote)
                .padding(.vertical, 8)
                .frame(maxWidth: .infinity)
                .background(.thinMaterial)
                .transition(.move(edge: .bottom).combined(with: .opacity))
        } else if model.isSyncing {
            HStack(spacing: 6) {
                ProgressView().controlSize(.small)
                Text("Syncing…").font(.footnote)
            }
            .padding(.vertical, 8)
            .frame(maxWidth: .infinity)
            .background(.thinMaterial)
        }
    }
}

/// `sheet(item:)` for anything identifiable, which `AccountView` is not by
/// itself — it comes from the bindings.
extension AccountView: Identifiable {}

extension View {
    func sheet<Item: Identifiable, Content: View>(
        item: Binding<Item?>,
        @ViewBuilder content: @escaping (Item) -> Content
    ) -> some View {
        sheet(isPresented: Binding(get: { item.wrappedValue != nil },
                                   set: { if !$0 { item.wrappedValue = nil } })) {
            if let value = item.wrappedValue { content(value) }
        }
    }
}

private struct SwipeIcon: View {
    let name: String

    var body: some View {
        #if os(iOS)
        Image(uiImage: UIImage(systemName: name,
                               withConfiguration: UIImage.SymbolConfiguration(weight: .bold))
            ?? UIImage())
        #else
        Image(systemName: name).fontWeight(.bold)
        #endif
    }
}
