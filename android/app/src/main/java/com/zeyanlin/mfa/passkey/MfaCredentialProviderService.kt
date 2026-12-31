package com.zeyanlin.mfa.passkey

import android.app.PendingIntent
import android.os.Build
import android.os.CancellationSignal
import android.os.OutcomeReceiver
import androidx.annotation.RequiresApi
import androidx.credentials.exceptions.ClearCredentialException
import androidx.credentials.exceptions.CreateCredentialException
import androidx.credentials.exceptions.CreateCredentialUnknownException
import androidx.credentials.exceptions.GetCredentialException
import androidx.credentials.exceptions.GetCredentialUnknownException
import androidx.credentials.provider.BeginCreateCredentialRequest
import androidx.credentials.provider.BeginCreateCredentialResponse
import androidx.credentials.provider.BeginCreatePublicKeyCredentialRequest
import androidx.credentials.provider.BeginGetCredentialRequest
import androidx.credentials.provider.BeginGetCredentialResponse
import androidx.credentials.provider.BeginGetPublicKeyCredentialOption
import androidx.credentials.provider.CreateEntry
import androidx.credentials.provider.CredentialEntry
import androidx.credentials.provider.CredentialProviderService
import androidx.credentials.provider.ProviderClearCredentialStateRequest
import androidx.credentials.provider.PublicKeyCredentialEntry
import com.zeyanlin.mfa.core.VaultHandle
import com.zeyanlin.mfa.core.use
import com.zeyanlin.mfa.platform.KeystoreSecrets
import com.zeyanlin.mfa.platform.VaultStore
import org.json.JSONObject

/**
 * The passkey provider: how a passkey in the vault becomes one a website can
 * use.
 *
 * **API 34 (Android 14) and above.** The Credential Manager provider API does
 * not exist before it, and there is no shim: on an older device this service is
 * simply never bound, the app works exactly as it did, and the passkey list in
 * Settings says why. `minSdk` stays at 29 because everything else here works
 * there.
 *
 * Unlike the Apple extension, this runs in the app's own process and UID, so
 * the vault file and the Keystore-wrapped key are reached the ordinary way —
 * there is no app group and no shared keychain to get wrong.
 *
 * Unlike on Apple, the system has **not** checked that the caller may ask for
 * this relying party: any app can name any site. [PasskeyActivity] answers only
 * the browsers on a list, and leaves the site to them.
 *
 * This service does **not** answer a request itself. Both of its callbacks hand
 * back entries carrying a [PendingIntent] into [PasskeyActivity], which is
 * where the user is actually asked and where the signing happens. That is the
 * shape the API requires: the system draws the chooser, and a provider that
 * tried to sign here would have no way to show a prompt.
 */
@RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
class MfaCredentialProviderService : CredentialProviderService() {

    /** A site wants a new passkey. */
    override fun onBeginCreateCredentialRequest(
        request: BeginCreateCredentialRequest,
        cancellationSignal: CancellationSignal,
        callback: OutcomeReceiver<BeginCreateCredentialResponse, CreateCredentialException>,
    ) {
        val publicKey = request as? BeginCreatePublicKeyCredentialRequest
        if (publicKey == null) {
            // Passwords and anything else: we store none, and saying so is
            // better than offering an entry that fails when tapped.
            callback.onError(CreateCredentialUnknownException("MFA only stores passkeys"))
            return
        }

        val relyingParty = relyingPartyOf(publicKey.requestJson)
        if (relyingParty == null) {
            callback.onError(CreateCredentialUnknownException("the request named no relying party"))
            return
        }

        // One entry, naming the app rather than the site: the system already
        // shows the site, and a second copy of it reads as a glitch.
        val entry = CreateEntry(
            accountName = "MFA",
            pendingIntent = PasskeyActivity.intentFor(
                context = this,
                action = PasskeyActivity.ACTION_CREATE,
                requestId = REQUEST_CREATE,
            ),
        )
        callback.onResult(BeginCreateCredentialResponse(createEntries = listOf(entry)))
    }

    /** A site wants to be signed in to. */
    override fun onBeginGetCredentialRequest(
        request: BeginGetCredentialRequest,
        cancellationSignal: CancellationSignal,
        callback: OutcomeReceiver<BeginGetCredentialResponse, GetCredentialException>,
    ) {
        val options = request.beginGetCredentialOptions
            .filterIsInstance<BeginGetPublicKeyCredentialOption>()
        if (options.isEmpty()) {
            callback.onError(GetCredentialUnknownException("MFA only provides passkeys"))
            return
        }

        try {
            val entries = mutableListOf<CredentialEntry>()
            // Opened once for the whole request and dropped straight after:
            // this is called while the user is looking at a chooser, and the
            // decrypted vault has no reason to outlive the answer.
            openVault().use { vault ->
                for (option in options) {
                    val relyingParty = relyingPartyOf(option.requestJson) ?: continue
                    for (passkey in vault.passkeysFor(relyingParty)) {
                        entries += PublicKeyCredentialEntry.Builder(
                            context = this,
                            username = passkey.userName.ifEmpty { passkey.rpId },
                            pendingIntent = PasskeyActivity.intentFor(
                                context = this,
                                action = PasskeyActivity.ACTION_GET,
                                requestId = REQUEST_GET,
                                credentialId = passkey.credentialId,
                            ),
                            beginGetPublicKeyCredentialOption = option,
                        ).build()
                    }
                }
            }

            // An empty response is correct and is not an error: it means we
            // have nothing for this site, and the system moves on to whatever
            // other provider the user has.
            callback.onResult(BeginGetCredentialResponse(credentialEntries = entries))
        } catch (error: Throwable) {
            // Includes the locked-vault case. The message is for the log; the
            // system shows its own wording, and ours could say which accounts
            // exist on the device.
            callback.onError(GetCredentialUnknownException("MFA could not read its vault"))
        }
    }

    /**
     * Nothing to clear.
     *
     * This is for providers that cache a "signed in as" state between
     * requests. We hold none: every request opens the vault, answers and lets
     * go, so there is no state for the system to ask us to forget.
     */
    override fun onClearCredentialStateRequest(
        request: ProviderClearCredentialStateRequest,
        cancellationSignal: CancellationSignal,
        callback: OutcomeReceiver<Void?, ClearCredentialException>,
    ) {
        callback.onResult(null)
    }

    /**
     * Opens the vault far enough to list what a site can use.
     *
     * Reads the data key and nothing else. This callback has no Activity and
     * no window, so it cannot prompt; the credential key that would let it
     * sign is left for [PasskeyActivity], which can. That separation is the
     * reason the passkey private keys have a key of their own — see
     * `mfa_core::passkey::CredentialKey`.
     */
    private fun openVault(): VaultHandle {
        val store = VaultStore(this)
        val file = store.read() ?: error("there is no vault on this device yet")
        val key = KeystoreSecrets(this).dataKey() ?: error("the vault key is not available")
        return VaultHandle.open(key, file)
    }

    private companion object {
        /**
         * Request codes for the two PendingIntents.
         *
         * Distinct, and that matters: two PendingIntents that differ only in
         * their extras and share a request code are the *same* PendingIntent
         * as far as the system is concerned, and the second one silently
         * reuses the first one's extras.
         */
        const val REQUEST_CREATE = 1
        const val REQUEST_GET = 2
    }
}

/**
 * The relying party id out of a WebAuthn request.
 *
 * At file scope rather than on either class: the service needs it to decide
 * what to offer, and [PasskeyActivity] needs it to hold the request to the
 * passkey's own site. It belongs to neither.
 *
 * It reads exactly one field of JSON a website, or any app, wrote. Nothing has
 * checked that the caller may name that site.
 */
internal fun relyingPartyOf(requestJson: String): String? = try {
    val json = JSONObject(requestJson)
    // Registration nests it under `rp`; an assertion has it at the top level
    // as `rpId`. Both spellings are in the spec.
    json.optJSONObject("rp")?.optString("id")?.ifEmpty { null }
        ?: json.optString("rpId").ifEmpty { null }
} catch (error: Throwable) {
    // Malformed JSON from a website is a thing that happens, and it has to be
    // "we have nothing for you", never a crash in a system service's callback.
    null
}
