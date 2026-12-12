import Foundation
import Security

/// The Keychain, holding the two 32-byte keys the core needs.
///
/// This is `mfa_core::platform::SecureStore` on Apple platforms, and it is the
/// one thing in the app that must not be faked with a file: the security model
/// rests on the OS holding the key.
///
/// Both items are `WhenUnlockedThisDeviceOnly`, which keeps them out of iCloud
/// Keychain and out of an encrypted device backup, so restoring a backup onto a
/// second phone does not bring the accounts with it. That is the behaviour we
/// want: moving to a new device goes through the encrypted backup file or a
/// sync target, both of which ask for the password.
///
/// There is deliberately no `SecAccessControl` on the items, and the reason is
/// not the obvious one. `.biometryCurrentSet` does lose the vault when a user
/// adds a fingerprint, so that one is out. But `.userPresence` would **not**
/// mean a prompt on every save, which is what this comment used to claim:
/// `VaultHandle` holds the key in memory and `seal()` never reads the keychain,
/// so the key is read exactly once per unlock — the same moment `Biometrics`
/// already prompts. The real objections are on the other platforms: Android
/// decrypts the vault in a system callback that has no UI to prompt from, and
/// Windows uses DPAPI, which has no user-presence option at all. Keeping all
/// four in step is worth more here than a gain on two of them.
/// `docs/assessment-data-key-user-presence.md` has the whole thing (spec §4,
/// question 12, still open).
enum KeychainStore {
    enum Key: String {
        /// Encrypts the local vault file.
        case vaultData = "vault-data-key"
        /// Shared by every device in the sync set.
        case sync = "sync-key"
        /// Seals the passkey private keys inside the vault document.
        ///
        /// Its own item rather than part of the vault data key, because the
        /// two are meant to be reachable under different conditions: the data
        /// key opens the list, this one signs. See
        /// `mfa_core::passkey::CredentialKey`.
        case credential = "credential-key"
    }

    enum Failure: LocalizedError {
        case unexpectedStatus(OSStatus)
        case wrongSize(Int)

        var errorDescription: String? {
            switch self {
            case let .unexpectedStatus(status):
                let message = SecCopyErrorMessageString(status, nil) as String? ?? "unknown"
                return localized("The keychain returned an error: \(message) (\(status)).")
            case let .wrongSize(size):
                return localized("The stored key is \(size) bytes; it should be 32.")
            }
        }
    }

    private static let service = "com.zeyanlin.mfa"

    /// Reads a key, or `nil` on a fresh install.
    static func load(_ key: Key) throws -> Data? {
        var query = baseQuery(key)
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne

        var item: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &item)
        switch status {
        case errSecSuccess:
            guard let data = item as? Data else { throw Failure.unexpectedStatus(status) }
            guard data.count == 32 else { throw Failure.wrongSize(data.count) }
            return data
        case errSecItemNotFound:
            return nil
        default:
            throw Failure.unexpectedStatus(status)
        }
    }

    /// Stores a key, replacing any existing one.
    static func store(_ key: Key, _ value: Data) throws {
        precondition(value.count == 32, "a key is 32 bytes")

        // Update in place when it is already there, so the item's attributes
        // are not quietly reset by a delete-and-add.
        let update = [kSecValueData as String: value]
        let status = SecItemUpdate(baseQuery(key) as CFDictionary, update as CFDictionary)
        if status == errSecSuccess { return }
        guard status == errSecItemNotFound else { throw Failure.unexpectedStatus(status) }

        var item = baseQuery(key)
        item[kSecValueData as String] = value
        item[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
        let added = SecItemAdd(item as CFDictionary, nil)
        guard added == errSecSuccess else { throw Failure.unexpectedStatus(added) }
    }

    /// Removes a key. Removing the vault key makes the vault file unreadable,
    /// which is what "reset the app" means.
    static func delete(_ key: Key) throws {
        let status = SecItemDelete(baseQuery(key) as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else {
            throw Failure.unexpectedStatus(status)
        }
    }

    // MARK: - sync target credentials

    /// Reads a sync target's token.
    ///
    /// Tokens live here and never in the vault: the vault's settings travel to
    /// the other devices, and a GitHub token must not.
    static func loadToken(targetID: String) throws -> String? {
        guard let data = try loadRaw(account: "token-\(targetID)") else { return nil }
        return String(data: data, encoding: .utf8)
    }

    static func storeToken(targetID: String, _ token: String) throws {
        try storeRaw(account: "token-\(targetID)", Data(token.utf8))
    }

    static func deleteToken(targetID: String) throws {
        try deleteRaw(account: "token-\(targetID)")
    }

    // MARK: - raw items

    private static func loadRaw(account: String) throws -> Data? {
        var query = query(account: account)
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne

        var item: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &item)
        switch status {
        case errSecSuccess: return item as? Data
        case errSecItemNotFound: return nil
        default: throw Failure.unexpectedStatus(status)
        }
    }

    private static func storeRaw(account: String, _ value: Data) throws {
        let update = [kSecValueData as String: value]
        let status = SecItemUpdate(query(account: account) as CFDictionary, update as CFDictionary)
        if status == errSecSuccess { return }
        guard status == errSecItemNotFound else { throw Failure.unexpectedStatus(status) }

        var item = query(account: account)
        item[kSecValueData as String] = value
        item[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
        let added = SecItemAdd(item as CFDictionary, nil)
        guard added == errSecSuccess else { throw Failure.unexpectedStatus(added) }
    }

    private static func deleteRaw(account: String) throws {
        let status = SecItemDelete(query(account: account) as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else {
            throw Failure.unexpectedStatus(status)
        }
    }

    private static func baseQuery(_ key: Key) -> [String: Any] {
        query(account: key.rawValue)
    }

    private static func query(account: String) -> [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            // Not synchronizable: see the type's documentation.
            kSecAttrSynchronizable as String: false,
            // Named explicitly so the credential-provider extension reads the
            // same items. It is already the app's default group — the group
            // name is the app's bundle id — so this moves nothing; it only
            // makes the sharing legible and identical on both platforms.
            kSecAttrAccessGroup as String: SharedContainer.keychainAccessGroup,
        ]
    }
}
