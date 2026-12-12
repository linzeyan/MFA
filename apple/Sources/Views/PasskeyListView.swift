import AuthenticationServices
import SwiftUI

/// The passkeys the vault holds.
///
/// A passkey cannot be read out and typed in the way a code can, so this
/// screen is not for *using* them — the OS does that through the credential
/// provider extension. It is for knowing what exists and being able to get
/// rid of one, which is the whole of what a user can do with a credential
/// they never see.
struct PasskeyListView: View {
    @EnvironmentObject private var model: AppModel

    @State private var passkeys: [PasskeyView] = []
    @State private var isExtensionEnabled = true
    @State private var pendingDeletion: PasskeyView?

    var body: some View {
        List {
            if !isExtensionEnabled {
                Section {
                    Label("MFA is not turned on for passkeys", systemImage: "exclamationmark.triangle")
                    Text(enableInstructions)
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
            }

            if passkeys.isEmpty {
                Section {
                    Text("No passkeys yet.")
                        .foregroundStyle(.secondary)
                } footer: {
                    // Said plainly, because there is no button here that
                    // creates one and a screen with no explanation reads as
                    // broken rather than as empty.
                    Text("""
                    Passkeys are created by websites, not here. When a site offers \
                    to create one, choose MFA.
                    """)
                }
            }

            ForEach(sites, id: \.self) { site in
                Section(site) {
                    ForEach(passkeys.filter { $0.rpId == site }, id: \.id) { passkey in
                        row(passkey)
                    }
                }
            }
        }
        .navigationTitle("Passkeys")
        .task { await reload() }
        .confirmationDialog(
            "Delete this passkey?",
            isPresented: .init(get: { pendingDeletion != nil },
                               set: { if !$0 { pendingDeletion = nil } }),
            titleVisibility: .visible
        ) {
            Button("Delete", role: .destructive) {
                if let doomed = pendingDeletion {
                    model.deletePasskey(id: doomed.id)
                    pendingDeletion = nil
                    Task { await reload() }
                }
            }
        } message: {
            // Not recoverable, and not the same as deleting an account: the
            // site keeps its half of the credential, so there is nothing to
            // restore and the only way back in is whatever else that site
            // accepts.
            Text("""
            You will no longer be able to sign in to \
            \(pendingDeletion?.rpId ?? "this site") with it from any of your \
            devices. This cannot be undone.
            """)
        }
    }

    private var sites: [String] {
        var seen: [String] = []
        for passkey in passkeys where !seen.contains(passkey.rpId) {
            seen.append(passkey.rpId)
        }
        return seen
    }

    private func row(_ passkey: PasskeyView) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(passkey.userName.isEmpty ? passkey.rpId : passkey.userName)
            if let display = passkey.userDisplayName,
               !display.isEmpty, display != passkey.userName {
                Text(display).font(.footnote).foregroundStyle(.secondary)
            }
            Text("Added \(created(passkey))")
                .font(.caption)
                .foregroundStyle(.secondary)
        }
        .swipeActions {
            Button("Delete", role: .destructive) { pendingDeletion = passkey }
        }
        .contextMenu {
            Button("Delete…", role: .destructive) { pendingDeletion = passkey }
        }
    }

    private func created(_ passkey: PasskeyView) -> String {
        let date = Date(timeIntervalSince1970: Double(passkey.createdAtMs) / 1000)
        return date.formatted(date: .abbreviated, time: .omitted)
    }

    private func reload() async {
        passkeys = model.passkeys()
        isExtensionEnabled = await ASCredentialIdentityStore.shared.state().isEnabled
    }

    /// Where the switch is. Worth spelling out: the extension is useless until
    /// the user turns it on, and nothing in the app can turn it on for them.
    private var enableInstructions: String {
        #if os(macOS)
        return localized("""
        Turn it on in System Settings › General › AutoFill & Passwords, then \
        add MFA under “Passwords from”.
        """)
        #else
        return localized("""
        Turn it on in Settings › General › AutoFill & Passwords, then add MFA \
        under “Passwords from”.
        """)
        #endif
    }
}
