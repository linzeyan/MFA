import Foundation

/// The two identifiers that let the app and its credential-provider extension
/// see the same vault.
///
/// An AutoFill credential provider is a separate process with its own
/// container. Without these it can be installed, enabled and asked to sign,
/// and it will find no vault and no key — which looks exactly like "the app
/// has no passkeys" and is the single most likely way to get this wrong.
enum SharedContainer {
    /// Where the vault file lives.
    ///
    /// The two platforms disagree about the format and neither accepts the
    /// other's: iOS requires the `group.` prefix and rejects a Team ID one,
    /// sandboxed macOS requires the Team ID prefix. The same string in both
    /// places silently yields a `nil` container on one of them.
    #if os(macOS)
    static let appGroup = "NKJSLB6HBR.group.com.zeyanlin.mfa"
    #else
    static let appGroup = "group.com.zeyanlin.mfa"
    #endif

    /// Where the vault data key lives.
    ///
    /// `$(AppIdentifierPrefix)com.zeyanlin.mfa` as written in the entitlements,
    /// resolved here. This is also the app's *default* keychain access group,
    /// because the group name matches the app's bundle id — so naming it
    /// explicitly changes nothing about where the existing items are, and only
    /// widens who may read them to the extension that declares the same group.
    static let keychainAccessGroup = "NKJSLB6HBR.com.zeyanlin.mfa"

    /// The group container, or `nil` when the entitlement is missing.
    ///
    /// `nil` is not recoverable and must not be worked around: a build without
    /// the app group would quietly write a vault the extension can never see.
    static var containerURL: URL? {
        FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: appGroup)
    }
}
