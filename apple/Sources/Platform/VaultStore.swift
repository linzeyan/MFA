import Foundation

/// Where the encrypted vault file lives, and how it is written.
///
/// This is `mfa_core::platform::VaultStorage` on Apple platforms. The write is
/// atomic because a vault truncated half way through is a vault that no longer
/// decrypts, and the user's accounts are not recoverable from it.
///
/// The file is in the app group container, not the app's own, so that the
/// credential-provider extension can read it. See [`SharedContainer`].
struct VaultStore {
    enum Failure: LocalizedError {
        case noGroupContainer

        var errorDescription: String? {
            localized("""
            The app could not reach its shared storage. This build is missing \
            the \(SharedContainer.appGroup) app group entitlement.
            """)
        }
    }

    let fileURL: URL

    /// `<group container>/vault.mfa`.
    init() throws {
        guard let base = SharedContainer.containerURL else { throw Failure.noGroupContainer }
        self.fileURL = base.appendingPathComponent("vault.mfa", isDirectory: false)
        try Self.adoptAnyVaultFromBeforeTheMove(to: fileURL)
    }

    /// Moves a vault written before the file lived in the group container.
    ///
    /// A one-time move, not a fallback: nothing reads the old path afterwards,
    /// and when there is nothing there this does nothing at all. It exists
    /// because the owner's own vault is the one upgrade path that has to work
    /// — the alternative is an app that starts up looking like a first run and
    /// quietly leaves the accounts stranded in a directory nobody opens.
    ///
    /// Delete this once the owner has launched a build containing it. There
    /// are no other users.
    private static func adoptAnyVaultFromBeforeTheMove(to destination: URL) throws {
        let manager = FileManager.default
        guard !manager.fileExists(atPath: destination.path) else { return }
        guard let support = manager.urls(for: .applicationSupportDirectory,
                                         in: .userDomainMask).first
        else { return }

        let legacy = support
            .appendingPathComponent("MFA", isDirectory: true)
            .appendingPathComponent("vault.mfa", isDirectory: false)
        guard manager.fileExists(atPath: legacy.path) else { return }

        // Move rather than copy: two vaults diverging would be worse than
        // either, because only one of them is the one being synced.
        try manager.moveItem(at: legacy, to: destination)
    }

    var exists: Bool {
        FileManager.default.fileExists(atPath: fileURL.path)
    }

    func read() throws -> Data? {
        exists ? try Data(contentsOf: fileURL) : nil
    }

    /// Writes the vault, atomically.
    ///
    /// `.atomic` writes a temporary file and renames it, so a crash or a full
    /// disk leaves the previous vault intact rather than a half-written one.
    func write(_ bytes: Data) throws {
        try bytes.write(to: fileURL, options: [.atomic])

        #if os(iOS)
        // Unreadable until the device is first unlocked after a boot, which
        // matches where the key lives.
        try FileManager.default.setAttributes(
            [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication],
            ofItemAtPath: fileURL.path
        )
        #endif

        // Nothing here belongs in a cloud backup: the key is device-only, so a
        // restored copy of the ciphertext would be useless anyway, and leaving
        // it out keeps the attack surface small.
        var resourceValues = URLResourceValues()
        resourceValues.isExcludedFromBackup = true
        var url = fileURL
        try? url.setResourceValues(resourceValues)
    }

    /// Deletes the vault file. Used when the user resets the app.
    func removeFile() throws {
        guard exists else { return }
        try FileManager.default.removeItem(at: fileURL)
    }
}
