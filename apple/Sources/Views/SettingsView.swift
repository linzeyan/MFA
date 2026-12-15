import SwiftUI

/// Settings. Everything here lives in the vault, so it travels to the other
/// devices, except where it says otherwise.
struct SettingsView: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.dismiss) private var dismiss

    @State private var lock = LockConfig(biometricEnabled: true,
                                         backgroundTimeoutSecs: 30)
    @State private var preferences = Preferences(clipboardClearSecs: 30, sort: .manual,
                                                         groupSort: .manual)
    @State private var isConfirmingReset = false
    @AppStorage(AppLanguage.defaultsKey, store: AppLanguage.defaults)
    private var language = AppLanguage.system

    var body: some View {
        Form {
            Section {
                Toggle("Lock MFA", isOn: $lock.biometricEnabled)
                    .onChange(of: lock.biometricEnabled) { _, _ in saveLock() }

                if lock.biometricEnabled {
                    Picker("Lock after", selection: $lock.backgroundTimeoutSecs) {
                        Text("Immediately").tag(UInt32(0))
                        Text("30 seconds").tag(UInt32(30))
                        Text("1 minute").tag(UInt32(60))
                        Text("5 minutes").tag(UInt32(300))
                    }
                    .onChange(of: lock.backgroundTimeoutSecs) { _, _ in saveLock() }
                }
            } header: {
                Text("Lock")
            } footer: {
                Text(lockFooter)
            }

            Section {
                Picker("Clear the clipboard after", selection: $preferences.clipboardClearSecs) {
                    Text("15 seconds").tag(UInt32(15))
                    Text("30 seconds").tag(UInt32(30))
                    Text("1 minute").tag(UInt32(60))
                }
                .onChange(of: preferences.clipboardClearSecs) { _, _ in savePreferences() }

                Picker("Order", selection: $preferences.sort) {
                    Text("As I arranged them").tag(SortMode.manual)
                    Text("By service name").tag(SortMode.issuerAsc)
                }
                .onChange(of: preferences.sort) { _, _ in savePreferences() }
            } header: {
                Text("List")
            } footer: {
                #if os(macOS)
                Text("""
                On the Mac the clipboard is cleared by MFA itself, so it only \
                happens while MFA is still running.
                """)
                #else
                Text("On iPhone and iPad the system clears it, even if MFA is closed.")
                #endif
            }

            Section {
                Picker("Language", selection: $language) {
                    Text("Follow system").tag(AppLanguage.system)
                    Text(verbatim: "English").tag(AppLanguage.english)
                    Text(verbatim: "正體中文").tag(AppLanguage.traditionalChinese)
                }
                .onChange(of: language) { _, new in new.applyToSystemStrings() }
            } footer: {
                Text("Buttons and messages drawn by the system follow the new language the next time MFA opens.")
            }

            Section("Sync and backup") {
                NavigationLink("Sync") { SyncSettingsView() }
                NavigationLink("Backup") { BackupView(mode: .both) {} }
            }

            Section {
                NavigationLink("Passkeys") { PasskeyListView() }
            } footer: {
                Text("""
                Passkeys sign you in without a password. They are stored in the \
                same vault as your codes and sync with it.
                """)
            }

            Section {
                Button("Delete everything on this device…", role: .destructive) {
                    isConfirmingReset = true
                }
            } footer: {
                Text("""
                Removes the vault and its key from this device. Accounts on other \
                devices and in backups are not touched. MFA version \(libraryVersion()).
                """)
            }
        }
        .formStyle(.grouped)
        .navigationTitle("Settings")
        .toolbar {
            #if os(iOS)
            ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
            #endif
        }
        .onAppear(perform: reload)
        .confirmationDialog("Delete everything on this device?",
                            isPresented: $isConfirmingReset, titleVisibility: .visible) {
            Button("Delete", role: .destructive) {
                model.resetEverything()
                dismiss()
            }
        } message: {
            Text("""
            Your accounts will be gone from this device and cannot be recovered \
            from it. Make sure you have a backup, or that another device has them.
            """)
        }
    }

    private var lockFooter: String {
        switch model.lockCapability {
        case let .biometrics(name):
            localized("MFA asks for \(name), or your device passcode if that does not work.")
        case .passcodeOnly:
            localized("MFA asks for your device passcode. Set up Face ID or Touch ID for something quicker.")
        case .none:
            localized("This device has no passcode and no biometrics, so MFA cannot lock. Set a device passcode first.")
        }
    }

    private func reload() {
        if let current = model.lockConfig() { lock = current }
        if let current = model.preferences() { preferences = current }
    }

    private func saveLock() { model.setLockConfig(lock) }
    /// Starts from the vault's copy, not the one loaded on appear: the group
    /// order is set from the Groups screen, which on the Mac can be open at
    /// the same time as this window.
    private func savePreferences() {
        guard var current = model.preferences() else { return }
        current.clipboardClearSecs = preferences.clipboardClearSecs
        current.sort = preferences.sort
        model.setPreferences(current)
    }
}
