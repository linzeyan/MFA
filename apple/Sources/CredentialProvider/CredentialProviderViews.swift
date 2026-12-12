import SwiftUI

/// The sheet shown when the user has opened AutoFill themselves and more than
/// one account could sign in.
///
/// Deliberately plain. This appears inside a system sheet over whatever app
/// asked, so it has no navigation of its own, no branding, and nothing to tap
/// except the thing the user came here to do.
struct PasskeyChooser: View {
    let relyingParty: String
    let passkeys: [PasskeyView]
    let onPick: (PasskeyView) -> Void
    let onCancel: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("Sign in to \(relyingParty)")
                .font(.headline)

            // No search and no sections: a user has one or two accounts at a
            // site, and a list that needs searching would mean something else
            // has gone wrong.
            ForEach(passkeys, id: \.id) { passkey in
                Button {
                    onPick(passkey)
                } label: {
                    HStack {
                        VStack(alignment: .leading) {
                            Text(passkey.userName.isEmpty ? passkey.rpId : passkey.userName)
                            if let display = passkey.userDisplayName, !display.isEmpty,
                               display != passkey.userName {
                                Text(display)
                                    .font(.footnote)
                                    .foregroundStyle(.secondary)
                            }
                        }
                        Spacer()
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }

            Spacer()
            Button("Cancel", action: onCancel)
        }
        .padding(20)
        .frame(minWidth: 280, minHeight: 200)
    }
}

/// The sheet shown when a site asks for a new passkey.
///
/// Names the site and the account before anything is created. A passkey is a
/// complete login credential, and the one question worth asking is whether
/// the user meant to give one to *this* site.
struct PasskeyRegistrationPrompt: View {
    let relyingParty: String
    let userName: String
    let onConfirm: () -> Void
    let onCancel: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("Create a passkey?")
                .font(.headline)

            VStack(alignment: .leading, spacing: 4) {
                Text(relyingParty)
                Text(userName)
                    .foregroundStyle(.secondary)
            }

            Text("""
            It will be saved in MFA and synced to your other devices wherever \
            your vault is.
            """)
            .font(.footnote)
            .foregroundStyle(.secondary)

            Spacer()
            HStack {
                Button("Cancel", action: onCancel)
                Spacer()
                Button("Create", action: onConfirm)
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(20)
        .frame(minWidth: 280, minHeight: 200)
    }
}
