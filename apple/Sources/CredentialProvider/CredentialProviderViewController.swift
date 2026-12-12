import AuthenticationServices
import LocalAuthentication
import SwiftUI

#if os(macOS)
import AppKit
typealias PlatformHostingController = NSHostingController
#else
import UIKit
typealias PlatformHostingController = UIHostingController
#endif

/// The AutoFill credential provider: how a passkey in the vault becomes a
/// passkey a website can use.
///
/// The OS owns this conversation, and the division of labour is the thing to
/// understand before changing anything here. The OS has already decided which
/// relying party is asking, checked that the caller is entitled to ask for it,
/// built the client data and hashed it. We are handed that hash and asked to
/// sign. We never see the client data, never parse anything the site sent, and
/// never decide whether a request is legitimate — it has information we do
/// not, and second-guessing it here would only be a second, worse origin check.
///
/// Four entry points, and they differ only in how much the user has already
/// been asked:
///
/// - `provideCredentialWithoutUserInteraction` — no UI allowed. Answer only if
///   nothing needs asking, otherwise report `userInteractionRequired` and the
///   OS calls the next one.
/// - `prepareInterfaceToProvideCredential` — UI allowed. Verify the user, then
///   sign.
/// - `prepareCredentialList` — the user opened the AutoFill sheet themselves
///   and is choosing.
/// - `prepareInterface(forPasskeyRegistration:)` — a site wants a new
///   credential.
final class CredentialProviderViewController: ASCredentialProviderViewController {
    // MARK: - signing, without any UI

    /// The quiet path: the OS is willing to complete the request with no
    /// prompt of its own, if we can answer immediately.
    ///
    /// We decline whenever the user has not been verified, rather than signing
    /// anyway. `ASExtensionError.userInteractionRequired` is not a failure —
    /// it is how the extension says "ask them first", and the OS then calls
    /// `prepareInterfaceToProvideCredential`.
    override func provideCredentialWithoutUserInteraction(
        for credentialRequest: ASCredentialRequest
    ) {
        guard let request = credentialRequest as? ASPasskeyCredentialRequest else {
            fail(.credentialIdentityNotFound)
            return
        }

        // `.preferred` means the site would like verification but will accept
        // the request without it. We still ask, because the vault is behind
        // the device lock and signing in silently with someone's passkey is
        // exactly what the lock is for.
        guard request.userVerificationPreference == .discouraged else {
            fail(.userInteractionRequired)
            return
        }

        let silent = LAContext()
        silent.interactionNotAllowed = true
        do {
            try complete(request, userVerified: false, context: silent)
        } catch KeychainStore.Failure.interactionRequired {
            fail(.userInteractionRequired)
        } catch {
            fail(.failed, underlying: error)
        }
    }

    /// The same request, now with permission to show something and to ask.
    override func prepareInterfaceToProvideCredential(for credentialRequest: ASCredentialRequest) {
        guard let request = credentialRequest as? ASPasskeyCredentialRequest else {
            fail(.credentialIdentityNotFound)
            return
        }

        let name = (request.credentialIdentity as? ASPasskeyCredentialIdentity)?
            .relyingPartyIdentifier ?? "this site"

        Task {
            let outcome = await Biometrics.authenticate(reason: localized("Sign in to \(name)"))
            switch outcome {
            case let .succeeded(context):
                do {
                    try complete(request, userVerified: true, context: context)
                } catch {
                    fail(.failed, underlying: error)
                }
            case .cancelled:
                fail(.userCanceled)
            case let .failed(message):
                fail(.failed, message: message)
            }
        }
    }

    /// Signs and hands the answer back.
    ///
    /// `userVerified` is what actually happened, not what the site asked for:
    /// the flag travels to the relying party inside the authenticator data and
    /// it may be deciding whether to require a second factor on the strength
    /// of it.
    private func complete(_ request: ASPasskeyCredentialRequest, userVerified: Bool,
                          context: LAContext) throws {
        guard let identity = request.credentialIdentity as? ASPasskeyCredentialIdentity else {
            throw ASExtensionError(.credentialIdentityNotFound)
        }

        let vault = try SharedVault.open(context: context)
        let assertion = try vault.signPasskey(
            credentialId: identity.credentialID,
            credentialKey: try SharedVault.credentialKey(),
            clientDataHash: request.clientDataHash,
            userVerified: userVerified
        )

        let credential = ASPasskeyAssertionCredential(
            userHandle: assertion.userHandle,
            relyingParty: identity.relyingPartyIdentifier,
            signature: assertion.signature,
            clientDataHash: request.clientDataHash,
            authenticatorData: assertion.authenticatorData,
            credentialID: assertion.credentialId
        )
        extensionContext.completeAssertionRequest(using: credential)
    }

    // MARK: - the list the user picks from

    /// The user opened the AutoFill sheet. Show what we have for the site.
    ///
    /// One match is still shown rather than signed automatically: this call
    /// means the user is choosing, and choosing includes seeing which account
    /// they are about to use.
    override func prepareCredentialList(
        for serviceIdentifiers: [ASCredentialServiceIdentifier],
        requestParameters: ASPasskeyCredentialRequestParameters
    ) {
        let relyingParty = requestParameters.relyingPartyIdentifier
        let clientDataHash = requestParameters.clientDataHash

        Task {
            let outcome = await Biometrics.authenticate(reason: localized("Sign in to \(relyingParty)"))
            guard case let .succeeded(context) = outcome else {
                fail(outcome.isCancellation ? .userCanceled : .failed)
                return
            }
            do {
                let vault = try SharedVault.open(context: context)
                let matches = vault.passkeysFor(rpId: relyingParty)
                guard !matches.isEmpty else {
                    fail(.credentialIdentityNotFound)
                    return
                }

                present(PasskeyChooser(
                    relyingParty: relyingParty,
                    passkeys: matches,
                    onPick: { [weak self] passkey in
                        self?.sign(passkey, relyingParty: relyingParty,
                                   clientDataHash: clientDataHash, context: context)
                    },
                    onCancel: { [weak self] in self?.fail(.userCanceled) }
                ))
            } catch {
                fail(.failed, underlying: error)
            }
        }
    }

    private func sign(_ passkey: PasskeyView, relyingParty: String, clientDataHash: Data,
                      context: LAContext) {
        Task {
            do {
                // Reopened rather than captured: the vault this was listed
                // from belongs to the call that listed it, and holding a
                // decrypted vault while the user chooses is a window with
                // no purpose.
                let vault = try SharedVault.open(context: context)
                let assertion = try vault.signPasskey(
                    credentialId: passkey.credentialId,
                    credentialKey: try SharedVault.credentialKey(),
                    clientDataHash: clientDataHash,
                    userVerified: true
                )
                // `await`: inside a Task, Swift resolves this to the async
                // overload rather than the completion-handler one.
                await extensionContext.completeAssertionRequest(using: ASPasskeyAssertionCredential(
                    userHandle: assertion.userHandle,
                    relyingParty: relyingParty,
                    signature: assertion.signature,
                    clientDataHash: clientDataHash,
                    authenticatorData: assertion.authenticatorData,
                    credentialID: assertion.credentialId
                ))
            } catch {
                fail(.failed, underlying: error)
            }
        }
    }

    // MARK: - registration

    /// A site wants a new credential.
    ///
    /// Always asks: this creates something, and the user should know which
    /// site they just gave a credential to.
    override func prepareInterface(forPasskeyRegistration registrationRequest: ASCredentialRequest) {
        guard let request = registrationRequest as? ASPasskeyCredentialRequest,
              let identity = request.credentialIdentity as? ASPasskeyCredentialIdentity
        else {
            fail(.credentialIdentityNotFound)
            return
        }

        // ES256 is the only algorithm we have. A site that will not take it
        // is told so, rather than handed a credential it cannot verify.
        guard request.supportedAlgorithms.contains(.ES256) else {
            fail(.failed, message: localized("This site requires a key type MFA does not support."))
            return
        }

        present(PasskeyRegistrationPrompt(
            relyingParty: identity.relyingPartyIdentifier,
            userName: identity.userName,
            onConfirm: { [weak self] in self?.register(request, identity: identity) },
            onCancel: { [weak self] in self?.fail(.userCanceled) }
        ))
    }

    private func register(_ request: ASPasskeyCredentialRequest,
                          identity: ASPasskeyCredentialIdentity) {
        Task {
            let outcome = await Biometrics.authenticate(
                reason: localized("Create a passkey for \(identity.relyingPartyIdentifier)")
            )
            guard case let .succeeded(context) = outcome else {
                fail(outcome.isCancellation ? .userCanceled : .failed)
                return
            }

            do {
                let now = Int64(Date().timeIntervalSince1970 * 1000)
                // Fetched before the vault is opened: a missing credential key
                // should fail without having written anything.
                let credentialKey = try SharedVault.credentialKey()
                // `mutate` seals and writes before returning, so by the time
                // the site hears about this credential, we have it saved.
                let registration = try SharedVault.mutate(context: context) { vault in
                    try vault.createPasskey(
                        request: PasskeyRequest(
                            rpId: identity.relyingPartyIdentifier,
                            rpName: nil,
                            userHandle: identity.userHandle,
                            userName: identity.userName,
                            userDisplayName: nil
                        ),
                        credentialKey: credentialKey,
                        userVerified: true,
                        nowMs: now
                    )
                }

                // Tell the OS it exists, so AutoFill offers it next time
                // without the app having to be opened.
                await CredentialIdentities.add(
                    relyingParty: identity.relyingPartyIdentifier,
                    userName: identity.userName,
                    credentialID: registration.credentialId,
                    userHandle: identity.userHandle
                )

                await extensionContext.completeRegistrationRequest(
                    using: ASPasskeyRegistrationCredential(
                        relyingParty: identity.relyingPartyIdentifier,
                        clientDataHash: request.clientDataHash,
                        credentialID: registration.credentialId,
                        attestationObject: registration.attestationObject
                    )
                )
            } catch {
                fail(.failed, underlying: error)
            }
        }
    }

    // MARK: - plumbing

    /// Puts a SwiftUI view on screen, filling the sheet the OS gave us.
    private func present(_ content: some View) {
        let hosting = PlatformHostingController(rootView: content.appLanguage())
        addChild(hosting)
        view.addSubview(hosting.view)
        hosting.view.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            hosting.view.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            hosting.view.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            hosting.view.topAnchor.constraint(equalTo: view.topAnchor),
            hosting.view.bottomAnchor.constraint(equalTo: view.bottomAnchor),
        ])
        #if !os(macOS)
        hosting.didMove(toParent: self)
        #endif
    }

    /// Ends the request with a reason the OS understands.
    ///
    /// The message is for the log, not the user: the OS shows its own wording,
    /// and ours could leak which accounts exist on the device.
    private func fail(_ code: ASExtensionError.Code,
                      message: String? = nil,
                      underlying: Error? = nil) {
        if let underlying {
            NSLog("MFA credential provider: %@", String(describing: underlying))
        } else if let message {
            NSLog("MFA credential provider: %@", message)
        }
        extensionContext.cancelRequest(withError: ASExtensionError(code))
    }
}

private extension Biometrics.Outcome {
    var isCancellation: Bool {
        if case .cancelled = self { return true }
        return false
    }
}

/// Builds an `ASExtensionError` from a code, which the initialiser does not do
/// directly.
private func ASExtensionError(_ code: ASExtensionError.Code) -> NSError {
    NSError(domain: ASExtensionErrorDomain, code: code.rawValue)
}
