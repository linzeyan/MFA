import Foundation
import LocalAuthentication

/// Opening the vault from inside the credential-provider extension.
///
/// The extension is its own process with its own lifetime: the OS starts it,
/// asks one question and tears it down. So there is no long-lived model here
/// and no caching — every request opens the file, answers, and lets go.
/// Holding a decrypted vault across requests would only widen the window in
/// which it is in memory, for no gain the user would notice.
///
/// It reaches the same file and the same key as the app through the app group
/// and the keychain access group; see `SharedContainer`.
enum SharedVault {
    enum Failure: LocalizedError {
        case noVault
        case noKey
        case noCredentialKey

        var errorDescription: String? {
            switch self {
            case .noVault:
                return localized("There is no MFA vault on this device yet.")
            case .noKey:
                return localized("MFA's vault key is not available to the extension.")
            case .noCredentialKey:
                return localized("MFA's passkey key is not available. Open MFA once, then try again.")
            }
        }
    }

    /// The key that seals the passkey private keys.
    ///
    /// Asked for only by signing and registration — never by listing, which is
    /// the point of the key being separate: an extension that is only showing
    /// the user what exists has no use for the material that can sign.
    ///
    /// Does not mint one when it is missing. Minting here could race the app
    /// and leave two different keys, so the app does it on every vault open
    /// and this refuses; see `AppModel.ensureCredentialKey`.
    static func credentialKey() throws -> Data {
        guard let key = try KeychainStore.load(.credential) else {
            throw Failure.noCredentialKey
        }
        return key
    }

    /// Opens the vault, or throws.
    ///
    /// On iOS the file is `completeUntilFirstUserAuthentication`, so this fails
    /// before the first unlock after a boot. That is the right failure: the key
    /// is `WhenUnlockedThisDeviceOnly` and would not be readable either.
    static func open(context: LAContext) throws -> VaultHandle {
        let store = try VaultStore()
        guard let file = try store.read() else { throw Failure.noVault }
        guard let key = try KeychainStore.load(.vaultData, context: context) else { throw Failure.noKey }
        return try VaultHandle.open(dataKey: key, file: file)
    }

    /// Opens the vault, runs a change, and writes it back.
    ///
    /// Only registration needs this. The write has to finish before the
    /// relying party is told anything: it stores the public key the instant it
    /// sees the response, and a private key we never wrote is an account the
    /// user can no longer get into. Signing changes nothing and goes through
    /// `open()` instead.
    static func mutate<T>(context: LAContext, _ change: (VaultHandle) throws -> T) throws -> T {
        let store = try VaultStore()
        guard let key = try KeychainStore.load(.vaultData, context: context) else { throw Failure.noKey }

        let vault: VaultHandle
        if let file = try store.read() {
            vault = try VaultHandle.open(dataKey: key, file: file)
        } else {
            // A site asking to register a passkey before the user has ever
            // opened the app. Making a vault here would make one with no lock
            // settings and no sync, behind the user's back; refusing sends
            // them to the app, which is where the decision belongs.
            throw Failure.noVault
        }

        let result = try change(vault)
        try store.write(try vault.seal())
        return result
    }
}
