import Foundation
import LocalAuthentication

/// The app-lock gate: Face ID, Touch ID, or the device passcode.
///
/// This is `mfa_core::platform::BiometricAuth` on Apple platforms. It uses
/// `.deviceOwnerAuthentication` rather than `.deviceOwnerAuthenticationWithBiometrics`
/// on purpose: that policy already falls back to the device passcode when a
/// face is not recognised or a finger is wet, so the user always has a way in.
///
/// This is the whole app lock. There is no PIN of ours behind it — the
/// passcode this falls back to is rate-limited by the Secure Enclave, where
/// four digits checked in our own process would not be.
enum Biometrics {
    enum Capability {
        /// Face ID or Touch ID is set up.
        case biometrics(String)
        /// No biometrics, but there is a passcode.
        case passcodeOnly
        /// Nothing: no biometrics and no passcode. The app cannot lock.
        case none
    }

    enum Outcome {
        case succeeded(LAContext)
        /// The user dismissed the prompt. Not a failure; do not nag.
        case cancelled
        /// Authentication failed or is locked out, with something to show.
        case failed(String)
    }

    static func capability() -> Capability {
        let context = LAContext()
        var error: NSError?

        if context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &error) {
            return .biometrics(name(for: context.biometryType))
        }
        if context.canEvaluatePolicy(.deviceOwnerAuthentication, error: &error) {
            return .passcodeOnly
        }
        return .none
    }

    /// Re-authenticates before an action that hands over secret material:
    /// putting a secret on screen, or writing a backup (spec §4, question 10).
    ///
    /// Succeeds without prompting when the device has no authentication at
    /// all, and that is deliberate rather than a hole. There is nothing to
    /// prompt with on such a device, and refusing would leave the user unable
    /// to export the backup file that is their only way of moving accounts to
    /// a new device — locking them out of their own data to protect it from
    /// them. The vault is no worse off either way: the app lock cannot be
    /// enabled on that device for the same reason.
    ///
    /// Not the same call as `authenticate`, because these two differ in what
    /// they are protecting and should be able to differ later: the app lock
    /// guards the whole session, this guards one action inside an unlocked
    /// one.
    static func authorize(reason: String) async -> Outcome {
        if case .none = capability() { return .succeeded(LAContext()) }
        return await authenticate(reason: reason)
    }

    /// Prompts the user. `reason` is shown by the OS, so it has to read as a
    /// sentence and be localised.
    static func authenticate(reason: String) async -> Outcome {
        let context = LAContext()
        // The OS's own wording for the fallback button is right; ours would
        // only be a worse translation.
        context.localizedFallbackTitle = nil

        do {
            let ok = try await context.evaluatePolicy(.deviceOwnerAuthentication,
                                                      localizedReason: reason)
            return ok ? .succeeded(context) : .failed(localized("Authentication did not succeed."))
        } catch let error as LAError {
            switch error.code {
            case .userCancel, .appCancel, .systemCancel:
                return .cancelled
            case .userFallback:
                // Only reachable if a fallback title is set; treated as a
                // cancel so the caller shows its own options.
                return .cancelled
            default:
                return .failed(error.localizedDescription)
            }
        } catch {
            return .failed(error.localizedDescription)
        }
    }

    private static func name(for type: LABiometryType) -> String {
        switch type {
        case .faceID: "Face ID"
        case .touchID: "Touch ID"
        case .opticID: "Optic ID"
        default: localized("biometrics")
        }
    }
}
