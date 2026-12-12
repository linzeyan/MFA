import AuthenticationServices
import Foundation

/// Telling the OS which passkeys exist, so AutoFill can offer them.
///
/// Without this the extension is never asked. `ASCredentialIdentityStore` is
/// what the system consults when a site requests a passkey and the app is not
/// running; the extension itself is only woken once the OS already believes
/// there is something to offer. A vault full of passkeys and an empty identity
/// store looks, from the outside, exactly like a vault with none.
///
/// Only identifiers go in — relying party, user name, credential id, user
/// handle. No key material: the store is the OS's index, not a second copy of
/// the vault, and everything in it is already known to the relying party.
enum CredentialIdentities {
    /// Replaces the whole index with the passkeys the vault currently holds.
    ///
    /// Replace rather than add: a passkey the user deleted has to stop being
    /// offered, and reconciling two lists by hand is how a deleted credential
    /// ends up still on the AutoFill sheet.
    static func replace(with passkeys: [PasskeyView]) async {
        let store = ASCredentialIdentityStore.shared
        guard await isEnabled(store) else { return }

        let identities = passkeys.map(identity)
        do {
            try await store.replaceCredentialIdentities(identities)
        } catch {
            // Not worth telling the user about: the vault is correct either
            // way, and the only symptom is that AutoFill does not offer a
            // passkey until the next time this runs.
            NSLog("MFA: could not update the credential identity store: %@",
                  String(describing: error))
        }
    }

    /// Adds one, for the extension: it has just registered a credential and
    /// has no business rewriting the whole index from inside a one-shot
    /// process.
    static func add(relyingParty: String, userName: String,
                    credentialID: Data, userHandle: Data) async {
        let store = ASCredentialIdentityStore.shared
        guard await isEnabled(store) else { return }

        let identity = ASPasskeyCredentialIdentity(
            relyingPartyIdentifier: relyingParty,
            userName: userName,
            credentialID: credentialID,
            userHandle: userHandle,
            recordIdentifier: nil
        )
        do {
            try await store.saveCredentialIdentities([identity])
        } catch {
            NSLog("MFA: could not record the new passkey with the OS: %@",
                  String(describing: error))
        }
    }

    /// Clears the index. Part of resetting the app: leaving entries behind
    /// would have the OS offering passkeys that no longer exist.
    static func removeAll() async {
        try? await ASCredentialIdentityStore.shared.removeAllCredentialIdentities()
    }

    private static func identity(for passkey: PasskeyView) -> ASPasskeyCredentialIdentity {
        ASPasskeyCredentialIdentity(
            relyingPartyIdentifier: passkey.rpId,
            userName: passkey.userName,
            credentialID: passkey.credentialId,
            userHandle: passkey.userHandle,
            // Our vault record id, so a future version can map an identity
            // back to a row without matching on the credential id.
            recordIdentifier: passkey.id
        )
    }

    /// Whether the user has turned the extension on.
    ///
    /// Writing to the store while it is disabled is an error, not a no-op, so
    /// this is asked first rather than caught afterwards.
    private static func isEnabled(_ store: ASCredentialIdentityStore) async -> Bool {
        await store.state().isEnabled
    }
}
