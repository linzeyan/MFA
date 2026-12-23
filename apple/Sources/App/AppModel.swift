import Foundation
import LocalAuthentication
import SwiftUI

/// The one piece of state the whole app reads.
///
/// It owns the open vault and nothing else owns a `VaultHandle`, so there is a
/// single place where "change something, then seal and write" happens. Every
/// mutation goes through `mutate`, which means a change can never be left
/// unsaved by a code path that forgot.
@MainActor
final class AppModel: ObservableObject {
    enum Phase: Equatable {
        /// Working out what we have.
        case loading
        /// No vault file: first run.
        case needsSetup
        /// There is a vault, and it is not open.
        case locked
        case unlocked
    }

    /// Something to show the user, with enough structure to act on.
    struct Alert: Identifiable {
        let id = UUID()
        var title: String
        var message: String
        /// Set when the right answer is to ask for the password again.
        var isWrongPassword = false
    }

    @Published private(set) var phase: Phase = .loading
    @Published private(set) var accounts: [AccountView] = []
    /// In display order. `accounts` is already sorted to match, ungrouped first.
    @Published private(set) var groups: [GroupView] = []
    @Published var query: String = ""
    /// A short-lived line under the list: "Copied", "Synced 2 accounts".
    @Published private(set) var status: String?
    @Published var alert: Alert?
    @Published private(set) var isSyncing = false
    @Published private(set) var hasSyncKey = false

    /// `nil` until the vault is open.
    private var vault: VaultHandle?
    private var dataKey: Data?
    private var store: VaultStore?
    private var ticker: Task<Void, Never>?
    private var statusReset: Task<Void, Never>?
    private var leftForeground: Date?

    var isLocked: Bool { phase == .locked }
    var lockCapability: Biometrics.Capability { Biometrics.capability() }

    // MARK: - lifecycle

    /// Works out whether this is a first run, and whether to lock.
    func start() {
        do {
            let store = try VaultStore()
            self.store = store
            #if DEBUG
            if StoreDemo.screen != nil {
                try? store.removeFile()
                createVault()
                var grouped = Set<Int>()
                if StoreDemo.screen?.hasPrefix("groups") == true {
                    for (name, members) in StoreDemo.groups {
                        let id = try? addGroup(name: name)
                        for index in members { add(uri: StoreDemo.uris[index], groupId: id) }
                        grouped.formUnion(members)
                    }
                }
                for (index, uri) in StoreDemo.uris.enumerated() where !grouped.contains(index) {
                    add(uri: uri, groupId: nil)
                }
                status = nil
                return
            }
            #endif

            guard store.exists else {
                phase = .needsSetup
                return
            }
            // There is a vault. If the lock is off we can open it straight
            // away; otherwise the lock screen asks first.
            if LockPreferences.isLockEnabled, case .none = Biometrics.capability() {
                // The device has no biometrics and no passcode, so there is
                // nothing to authenticate against. Opening is the only option
                // that is not "the user can never see their codes again".
                openVault()
            } else if LockPreferences.isLockEnabled {
                phase = .locked
            } else {
                openVault()
            }
        } catch {
            present(error, title: "Could not start")
            phase = .needsSetup
        }
    }

    /// First run: make a key, store it, and write an empty vault.
    func createVault() {
        guard let store else { return }
        do {
            let key = generateDataKey()
            // Store the key before sealing anything with it: the other order
            // leaves a vault file nothing can read.
            try KeychainStore.storeVaultKey(key, requirePresence: vaultKeyNeedsPresence)
            dataKey = key

            let vault = try VaultHandle.create(dataKey: key)
            try store.write(try vault.seal())
            adopt(vault)
        } catch {
            present(error, title: "Could not create your vault")
        }
    }

    /// Asks the OS to authenticate, then opens the vault.
    func unlock() async {
        let outcome = await Biometrics.authenticate(reason: localized("Unlock your verification codes"))
        switch outcome {
        case let .succeeded(context):
            openVault(context: context)
        case .cancelled:
            break
        case let .failed(message):
            alert = Alert(title: localized("Could not unlock"), message: message)
        }
    }

    func lock() {
        ticker?.cancel()
        ticker = nil
        dataKey = nil
        accounts = []
        groups = []
        query = ""
        vault = nil
        phase = .locked
    }

    /// Called when the app stops being frontmost.
    func enteredBackground() {
        leftForeground = Date()
    }

    /// Called when the app comes back. Re-locks if it was away long enough.
    func enteredForeground() {
        guard phase == .unlocked, LockPreferences.isLockEnabled else { return }
        guard let left = leftForeground else { return }
        leftForeground = nil

        if Date().timeIntervalSince(left) >= LockPreferences.backgroundTimeout {
            lock()
        }
    }

    private func openVault(context: LAContext? = nil) {
        guard let store else { return }
        do {
            guard let key = try KeychainStore.load(.vaultData, context: context) else {
                // The file is there but the key is gone: an OS restore onto a
                // new device, or a keychain reset. The ciphertext is useless
                // now, and saying so is better than an unexplained failure.
                alert = Alert(
                    title: localized("This vault cannot be opened"),
                    message: localized("""
                    Its key was stored only on the device it was created on, and \
                    it is no longer there. Restore from an encrypted backup or a \
                    sync target to get your accounts back.
                    """)
                )
                phase = .needsSetup
                return
            }
            guard let file = try store.read() else {
                phase = .needsSetup
                return
            }
            dataKey = key
            adopt(try VaultHandle.open(dataKey: key, file: file))
        } catch {
            present(error, title: "Could not open your vault")
        }
    }

    private func adopt(_ vault: VaultHandle) {
        self.vault = vault
        ensureCredentialKey()
        readSyncKeyState()
        LockPreferences.mirror(vault.lockConfig())
        protectVaultKey()
        phase = .unlocked
        refresh()
        startTicking()
        // The vault is the source of truth and the OS's index is a cache of
        // it, so it is republished on every open rather than only when the
        // list changes. A restore from backup or a sync that happened while
        // the app was closed would otherwise leave the two disagreeing.
        publishCredentialIdentities()
    }

    /// Recomputes the list once a second, so the codes and the countdown rings
    /// stay right without every row owning a timer.
    private func startTicking() {
        ticker?.cancel()
        ticker = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(1))
                guard let self else { return }
                await MainActor.run { self.refresh() }
            }
        }
    }

    private func refresh() {
        guard let vault else { return }
        let now = UInt64(Date().timeIntervalSince1970)
        groups = vault.groups()
        do {
            accounts = query.trimmingCharacters(in: .whitespaces).isEmpty
                ? try vault.accounts(nowSecs: now)
                : try vault.search(query: query, nowSecs: now)
        } catch {
            present(error, title: "Could not read your accounts")
        }
    }

    /// Re-runs the search when the query changes.
    func queryChanged() { refresh() }

    // MARK: - mutations

    /// Runs a change and saves, or reports why it could not.
    ///
    /// Everything that writes goes through here: that is what guarantees a
    /// change is never left only in memory.
    private func mutate(_ title: LocalizedStringResource, _ change: (VaultHandle) throws -> Void) {
        do {
            _ = try commit(change)
        } catch {
            present(error, title: title)
        }
    }

    /// `mutate` for the callers that report a failure themselves.
    private func commit<T>(_ change: (VaultHandle) throws -> T) throws -> T? {
        guard let vault, let store else { return nil }
        let result = try change(vault)
        try store.write(try vault.seal())
        LockPreferences.mirror(vault.lockConfig())
        protectVaultKey()
        refresh()
        return result
    }

    private var vaultKeyNeedsPresence: Bool {
        #if os(iOS)
        if case .none = Biometrics.capability() { return false }
        return LockPreferences.isLockEnabled
        #else
        return false
        #endif
    }

    private func protectVaultKey() {
        let wanted = vaultKeyNeedsPresence
        guard let dataKey, KeychainStore.vaultKeyRequiresPresence != wanted else { return }
        do {
            try KeychainStore.storeVaultKey(dataKey, requirePresence: wanted)
        } catch {
            try? KeychainStore.storeVaultKey(dataKey, requirePresence: false)
            present(error, title: "Could not protect the vault key")
        }
    }

    private var nowMs: Int64 { Int64(Date().timeIntervalSince1970 * 1000) }

    /// Adds a scanned or pasted URI. Returns whether it was new.
    @discardableResult
    func add(uri: String, groupId: String?) -> Bool {
        guard let vault else { return false }
        do {
            let existing = try vault.duplicateOfUri(uri: uri)
            mutate("Could not add that account") {
                _ = try $0.addUri(uri: uri, groupId: groupId, nowMs: nowMs)
            }
            if existing != nil {
                show("You already had that account")
                return false
            }
            show("Added")
            return true
        } catch {
            present(error, title: "Could not add that account")
            return false
        }
    }

    func add(draft: AccountDraft, groupId: String?) {
        mutate("Could not add that account") {
            _ = try $0.addManual(draft: draft, groupId: groupId, nowMs: nowMs)
        }
        show("Added")
    }

    func delete(id: String) {
        mutate("Could not delete that account") { try $0.delete(id: id, nowMs: nowMs) }
    }

    func setNote(id: String, note: String?) {
        mutate("Could not save the note") { try $0.setNote(id: id, note: note, nowMs: nowMs) }
    }

    func setTotp(id: String, algorithm: String, digits: Int, period: Int) {
        mutate("Could not change the code settings") {
            try $0.setTotp(id: id, algorithm: algorithm, digits: UInt8(digits),
                           period: UInt32(period), nowMs: nowMs)
        }
    }

    func rename(id: String, issuer: String?, account: String) {
        mutate("Could not rename that account") {
            try $0.rename(id: id, issuer: issuer, accountName: account, nowMs: nowMs)
        }
    }

    /// Moves accounts within one section; `ids` is that section's accounts only.
    func move(inGroup groupId: String?, ids: [String], from source: IndexSet, to destination: Int) {
        var ids = ids
        ids.move(fromOffsets: source, toOffset: destination)
        mutate("Could not reorder") { try $0.reorder(groupId: groupId, ids: ids, nowMs: nowMs) }
    }

    // MARK: - groups

    /// Throws rather than presenting: the name sheet shows a taken name under
    /// its field, and an alert behind a sheet would not appear until it closed.
    @discardableResult
    func addGroup(name: String) throws -> String? {
        try commit { try $0.addGroup(name: name, nowMs: nowMs) }
    }

    func renameGroup(id: String, name: String) throws {
        _ = try commit { try $0.renameGroup(id: id, name: name, nowMs: nowMs) }
    }

    func deleteGroup(id: String) {
        mutate("Could not delete that group") { try $0.deleteGroup(id: id, nowMs: nowMs) }
    }

    func setGroupSort(id: String, sort: SortMode) {
        mutate("Could not save the group") { try $0.setGroupSort(id: id, sort: sort, nowMs: nowMs) }
    }

    func moveToGroup(id: String, groupId: String?) {
        mutate("Could not move that account") {
            try $0.moveToGroup(id: id, groupId: groupId, nowMs: nowMs)
        }
    }

    func moveGroups(from source: IndexSet, to destination: Int) {
        var ids = groups.map(\.id)
        ids.move(fromOffsets: source, toOffset: destination)
        mutate("Could not reorder") { try $0.reorderGroups(ids: ids, nowMs: nowMs) }
    }

    func setGroupOrder(_ order: GroupSortMode) {
        guard var preferences = vault?.preferences() else { return }
        preferences.groupSort = order
        setPreferences(preferences)
    }

    func copy(_ account: AccountView) {
        guard let vault else { return }
        let seconds = vault.preferences().clipboardClearSecs
        let willClear = Clipboard.copy(code: account.code, clearAfter: seconds)
        show(willClear ? "Copied — clears in \(seconds)s" : "Copied")
    }

    /// The `otpauth://` URI for a QR code to move the account elsewhere.
    ///
    /// This contains the secret, which is why it is a separate, deliberate
    /// call and not part of the list.
    func exportURI(id: String) -> String? {
        guard let vault else { return nil }
        do {
            return try vault.accountUri(id: id)
        } catch {
            present(error, title: "Could not read that account")
            return nil
        }
    }

    // MARK: - passkeys

    /// Every stored passkey, grouped by site.
    ///
    /// Read on demand rather than published: unlike the codes, this list does
    /// not change once a second, and the only screen that wants it is the one
    /// the user has opened.
    func passkeys() -> [PasskeyView] { vault?.passkeys() ?? [] }

    func deletePasskey(id: String) {
        mutate("Could not delete that passkey") { try $0.deletePasskey(id: id, nowMs: nowMs) }
        publishCredentialIdentities()
        show("Passkey deleted")
    }

    /// Tells the OS which passkeys exist, so AutoFill offers them.
    ///
    /// Called after anything that changes the list, including a sync: a
    /// passkey that arrived from another device is useless until the system
    /// knows about it, and the symptom — AutoFill not offering a passkey that
    /// is plainly in the app's list — gives nothing away about the cause.
    func publishCredentialIdentities() {
        let passkeys = self.passkeys()
        Task { await CredentialIdentities.replace(with: passkeys) }
    }

    // MARK: - settings

    func lockConfig() -> LockConfig? { vault?.lockConfig() }
    func preferences() -> Preferences? { vault?.preferences() }
    func syncTargets() -> [SyncTargetView] { vault?.syncTargets() ?? [] }

    func setLockConfig(_ config: LockConfig) {
        mutate("Could not save the lock settings") { $0.setLockConfig(config: config, nowMs: nowMs) }
    }

    func setPreferences(_ preferences: Preferences) {
        mutate("Could not save your settings") {
            $0.setPreferences(preferences: preferences, nowMs: nowMs)
        }
    }

    @discardableResult
    func upsertSyncTarget(_ target: SyncTargetView) -> String? {
        var newID: String?
        mutate("Could not save that sync target") {
            newID = try $0.upsertSyncTarget(target: target, nowMs: nowMs)
        }
        return newID
    }

    func removeSyncTarget(id: String) {
        mutate("Could not remove that sync target") {
            try $0.removeSyncTarget(id: id, nowMs: nowMs)
        }
        try? KeychainStore.deleteToken(targetID: id)
        FolderBookmarks.forget(targetID: id)
    }

    // MARK: - backup

    func exportBackup(password: String) async -> Data? {
        guard let vault else { return nil }
        do {
            return try await Task.detached { try vault.exportBackup(password: password) }.value
        } catch {
            present(error, title: "Could not export")
            return nil
        }
    }

    func importBackup(_ file: Data, password: String) async {
        guard let vault, let store else { return }
        do {
            let summary = try await Task.detached {
                try vault.importBackup(file: file, password: password)
            }.value
            // Only write once the import succeeded: the core leaves the vault
            // untouched on a wrong password, and so should the file.
            try store.write(try vault.seal())
            refresh()
            show(summary.added == 0
                 ? "Nothing new in that backup"
                 : "Restored \(summary.added) accounts")
        } catch {
            present(error, title: "Could not import")
        }
    }

    // MARK: - migration

    func importMigration(uris: [String]) {
        guard let vault else { return }
        do {
            let result = try vault.importMigration(uris: uris, nowMs: nowMs)
            try store?.write(try vault.seal())
            refresh()

            if result.skipped.isEmpty {
                show("Imported \(result.summary.added) accounts")
            } else {
                // Never silent: a user told nothing will assume everything
                // came across and find out when they cannot log in.
                let names = result.skipped.map { "\($0.displayName) — \($0.reason)" }
                alert = Alert(
                    title: localized("Imported \(result.summary.added), skipped \(result.skipped.count)"),
                    message: names.joined(separator: "\n")
                )
            }
        } catch {
            present(error, title: "Could not import")
        }
    }

    // MARK: - sync

    func syncNow() async {
        guard let vault, let store, !isSyncing else { return }
        // `try?` already flattens the throw and the missing-key case into one
        // Optional, so there is a single level to unwrap, not two.
        guard let syncKey = try? KeychainStore.load(.sync) else {
            alert = Alert(title: localized("Sync is not set up"),
                          message: localized("Add a sync target in Settings first."))
            return
        }

        isSyncing = true
        defer { isSyncing = false }

        let result = await SyncCoordinator(vault: vault, syncKey: syncKey).run()
        do {
            try store.write(try vault.seal())
        } catch {
            present(error, title: "Synced, but could not save locally")
            return
        }
        refresh()

        if let first = result.problems.first {
            alert = Alert(title: localized("Sync had a problem"),
                          message: result.problems.count == 1
                            ? "\(first.label): \(first.message)"
                            : result.problems.map { "\($0.label): \($0.message)" }
                                .joined(separator: "\n"))
            return
        }
        show(text: summaryLine(result.summary))
    }

    /// Mints this device's credential key if it does not have one.
    ///
    /// Called whenever a vault is opened, so "the vault is open" implies "the
    /// passkey key exists". The credential-provider extension deliberately
    /// does *not* do this: two processes that each mint on demand would mint
    /// two different keys and one would overwrite the other, leaving passkeys
    /// that nothing can open. The app always runs before the extension can —
    /// the extension refuses to create a vault — so minting here is enough.
    ///
    /// If the item is gone but the vault still has passkeys, this mints a key
    /// that will not open them, and signing says exactly that. Papering over
    /// it with a warning here would be guessing; the error at the point of use
    /// is the honest version.
    private func ensureCredentialKey() {
        guard (try? KeychainStore.load(.credential)) ?? nil == nil else { return }
        try? KeychainStore.store(.credential, generateCredentialKey())
    }

    /// Starts a new sync set on this device.
    ///
    /// The set brings its own credential key, so any passkeys already on this
    /// device are resealed under it first. The vault is written before the
    /// keychain is touched: if the write fails, nothing has changed and the
    /// user can try again. The other order would leave a stored key that does
    /// not match the file.
    func createSyncSet() {
        guard let vault, let store else { return }
        do {
            let keys = newSetKeys()
            if let current = try KeychainStore.load(.credential) {
                _ = try vault.adoptCredentialKey(from: current, to: keys.credential)
                try store.write(try vault.seal())
            }
            try KeychainStore.store(.sync, keys.sync)
            try KeychainStore.store(.credential, keys.credential)
            readSyncKeyState()
            show("Sync set up on this device")
        } catch {
            present(error, title: "Could not set up sync")
        }
    }

    /// Joins an existing sync set using the key file on a target.
    ///
    /// Same ordering as `createSyncSet`, for the same reason.
    func joinSyncSet(keyFile: Data, password: String) async {
        guard let vault, let store else { return }
        do {
            let keys = try await Task.detached {
                try unwrapSetKeys(keyFile: keyFile, password: password)
            }.value
            if let current = try KeychainStore.load(.credential) {
                _ = try vault.adoptCredentialKey(from: current, to: keys.credential)
                try store.write(try vault.seal())
            }
            try KeychainStore.store(.sync, keys.sync)
            try KeychainStore.store(.credential, keys.credential)
            readSyncKeyState()
            show("This device has joined")
        } catch {
            present(error, title: "Could not join")
        }
    }

    /// Publishes the wrapped sync set keys to every enabled target, so another
    /// device can join. Returns a message when it could not.
    func publishKeyFile(password: String) async -> String? {
        guard let vault else { return localized("The vault is not open.") }
        guard let key = ((try? KeychainStore.load(.sync)) ?? nil),
              let credential = ((try? KeychainStore.load(.credential)) ?? nil)
        else {
            return localized("Sync is not set up on this device yet.")
        }
        do {
            try await SyncCoordinator(vault: vault, syncKey: key)
                .publishKeyFile(credentialKey: credential, password: password)
            show("Key file published")
            return nil
        } catch {
            if case let MfaError.Failed(_, message) = error { return message }
            return error.localizedDescription
        }
    }

    private func readSyncKeyState() {
        hasSyncKey = ((try? KeychainStore.load(.sync)) ?? nil) != nil
    }

    private func summaryLine(_ summary: MergeSummary) -> String {
        guard summary.changed else { return localized("Already up to date") }
        var parts: [String] = []
        if summary.added > 0 { parts.append(localized("\(summary.added) added")) }
        if summary.updated > 0 { parts.append(localized("\(summary.updated) updated")) }
        if summary.deleted > 0 { parts.append(localized("\(summary.deleted) removed")) }
        if summary.deduped > 0 { parts.append(localized("\(summary.deduped) duplicates merged")) }
        // Counted separately on purpose: the parts above are a sentence about
        // accounts, and a passkey folded into "2 added" would make it false.
        if summary.passkeysChanged > 0 {
            parts.append(localized("\(summary.passkeysChanged) passkeys"))
        }
        return parts.isEmpty
            ? localized("Synced")
            : localized("Synced: \(parts.joined(separator: localized(", ")))")
    }

    // MARK: - reset

    /// Deletes everything on this device.
    ///
    /// Takes the key out of the Keychain as well as the file: leaving the key
    /// behind would mean a recovered file could still be read.
    func resetEverything() {
        lock()
        try? store?.removeFile()
        try? KeychainStore.delete(.vaultData)
        try? KeychainStore.delete(.sync)
        readSyncKeyState()
        try? KeychainStore.delete(.credential)
        // Without this the OS goes on offering passkeys that no longer exist,
        // and the extension answers every one of them with "not found".
        Task { await CredentialIdentities.removeAll() }
        phase = .needsSetup
    }

    // MARK: - reporting

    private func show(_ message: LocalizedStringResource) {
        show(text: localized(message))
    }

    private func show(text message: String) {
        status = message
        statusReset?.cancel()
        statusReset = Task { [weak self] in
            try? await Task.sleep(for: .seconds(3))
            guard let self, !Task.isCancelled else { return }
            await MainActor.run { self.status = nil }
        }
    }

    private func present(_ error: Error, title: LocalizedStringResource) {
        let title = localized(title)
        if case let MfaError.Failed(kind, message) = error {
            alert = Alert(title: title, message: message, isWrongPassword: kind == .wrongPassword)
        } else {
            alert = Alert(title: title, message: error.localizedDescription)
        }
    }
}
