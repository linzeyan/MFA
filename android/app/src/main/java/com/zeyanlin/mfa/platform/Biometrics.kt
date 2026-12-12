package com.zeyanlin.mfa.platform

import androidx.biometric.BiometricManager
import androidx.biometric.BiometricManager.Authenticators
import androidx.biometric.BiometricPrompt
import androidx.fragment.app.FragmentActivity
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlin.coroutines.resume

/**
 * The app-lock gate (spec §4).
 *
 * This is `mfa_core::platform::BiometricAuth` on Android. The authenticators
 * are `BIOMETRIC_STRONG or DEVICE_CREDENTIAL`, so a failed fingerprint falls
 * back to the device PIN, pattern or password — which the system rate-limits
 * and we could not. That is the whole app lock; there is nothing of ours
 * behind it, for the same reason as on Apple platforms.
 */
object Biometrics {

    sealed interface Capability {
        /** Fingerprint or face is enrolled. */
        data object Biometric : Capability
        /** No biometrics, but there is a PIN, pattern or password. */
        data object CredentialOnly : Capability
        /** Nothing is set up, so the app cannot lock. */
        data object None : Capability
    }

    sealed interface Outcome {
        data object Succeeded : Outcome
        /** The user dismissed the prompt. Not a failure; do not nag. */
        data object Cancelled : Outcome
        data class Failed(val message: String) : Outcome
    }

    private const val AUTHENTICATORS =
        Authenticators.BIOMETRIC_STRONG or Authenticators.DEVICE_CREDENTIAL

    fun capability(activity: FragmentActivity): Capability {
        val manager = BiometricManager.from(activity)
        return when {
            manager.canAuthenticate(Authenticators.BIOMETRIC_STRONG) ==
                BiometricManager.BIOMETRIC_SUCCESS -> Capability.Biometric

            manager.canAuthenticate(Authenticators.DEVICE_CREDENTIAL) ==
                BiometricManager.BIOMETRIC_SUCCESS -> Capability.CredentialOnly

            else -> Capability.None
        }
    }

    /**
     * Re-authenticates before an action that hands over secret material:
     * putting a secret on screen, or writing a backup (spec §4, question 10).
     *
     * Succeeds without prompting when the device has nothing enrolled — no
     * biometric, no PIN, no pattern — and that is deliberate rather than a
     * hole. There is nothing to prompt with, and refusing would leave the
     * user unable to export the backup file that is their only way of moving
     * accounts to a new device: locked out of their own data to protect it
     * from them. The vault is no worse off either way, because the app lock
     * cannot be enabled on that device for the same reason.
     *
     * Deliberately not the same call as [authenticate]: the app lock guards a
     * whole session, this guards one action inside an unlocked one, and the
     * two should be able to diverge.
     */
    suspend fun authorize(
        activity: FragmentActivity,
        title: String,
        subtitle: String,
    ): Outcome =
        if (capability(activity) is Capability.None) Outcome.Succeeded
        else authenticate(activity, title, subtitle)

    /**
     * Prompts the user. Both strings are shown by the system.
     *
     * No defaults on purpose. They used to be hard-coded as "Unlock MFA" /
     * "Your verification codes are locked", which the passkey provider
     * inherited — so signing in to a website prompted with a sentence about
     * verification codes. A default would have kept that.
     */
    suspend fun authenticate(
        activity: FragmentActivity,
        title: String,
        subtitle: String,
    ): Outcome =
        suspendCancellableCoroutine { continuation ->
            val prompt = BiometricPrompt(
                activity,
                activity.mainExecutor,
                object : BiometricPrompt.AuthenticationCallback() {
                    override fun onAuthenticationSucceeded(
                        result: BiometricPrompt.AuthenticationResult,
                    ) {
                        if (continuation.isActive) continuation.resume(Outcome.Succeeded)
                    }

                    override fun onAuthenticationError(code: Int, message: CharSequence) {
                        if (!continuation.isActive) return
                        val outcome = when (code) {
                            BiometricPrompt.ERROR_USER_CANCELED,
                            BiometricPrompt.ERROR_NEGATIVE_BUTTON,
                            BiometricPrompt.ERROR_CANCELED,
                            -> Outcome.Cancelled

                            else -> Outcome.Failed(message.toString())
                        }
                        continuation.resume(outcome)
                    }

                    // onAuthenticationFailed is a single rejected finger; the
                    // prompt stays up and tries again, so it is not an outcome.
                },
            )

            prompt.authenticate(
                BiometricPrompt.PromptInfo.Builder()
                    .setTitle(title)
                    .setSubtitle(subtitle)
                    .setAllowedAuthenticators(AUTHENTICATORS)
                    .setConfirmationRequired(false)
                    .build(),
            )

            continuation.invokeOnCancellation { prompt.cancelAuthentication() }
        }
}
