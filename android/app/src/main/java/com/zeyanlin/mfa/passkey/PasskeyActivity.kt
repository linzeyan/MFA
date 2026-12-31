package com.zeyanlin.mfa.passkey

import android.app.Activity
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Bundle
import androidx.annotation.RequiresApi
import androidx.credentials.CreatePublicKeyCredentialResponse
import androidx.credentials.PublicKeyCredential
import androidx.credentials.exceptions.CreateCredentialUnknownException
import androidx.credentials.exceptions.GetCredentialUnknownException
import androidx.credentials.exceptions.domerrors.SecurityError
import androidx.credentials.exceptions.publickeycredential.CreatePublicKeyCredentialDomException
import androidx.credentials.exceptions.publickeycredential.GetPublicKeyCredentialDomException
import androidx.credentials.provider.CallingAppInfo
import androidx.credentials.provider.PendingIntentHandler
import androidx.credentials.provider.ProviderCreateCredentialRequest
import androidx.lifecycle.lifecycleScope
import com.zeyanlin.mfa.core.PasskeyRequest
import com.zeyanlin.mfa.core.VaultHandle
import com.zeyanlin.mfa.core.use
import com.zeyanlin.mfa.platform.Biometrics
import com.zeyanlin.mfa.platform.KeystoreSecrets
import com.zeyanlin.mfa.platform.VaultStore
import kotlinx.coroutines.launch
import org.json.JSONObject
import android.util.Base64
import com.zeyanlin.mfa.R
import androidx.appcompat.app.AppCompatActivity

/**
 * Where a passkey request is actually answered.
 *
 * [MfaCredentialProviderService] only hands the system entries; tapping one
 * launches this. That split is the API's, and it is the right one: the system
 * draws the chooser, and the provider cannot show a prompt from inside a
 * service callback.
 *
 * An [AppCompatActivity] because `BiometricPrompt` needs one. It has no UI of
 * its own — no layout is set — so the only thing the user sees is the system's
 * biometric prompt over whatever app asked.
 *
 * Every exit goes through [finishWith] or [fail], and both call `finish()`. An
 * activity in this position that returns without setting a result leaves the
 * calling app waiting on a request that will never be answered.
 */
@RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
class PasskeyActivity : AppCompatActivity() {

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        when (intent.getStringExtra(EXTRA_ACTION)) {
            ACTION_CREATE -> handleCreate()
            ACTION_GET -> handleGet()
            else -> fail("MFA was launched without a passkey request")
        }
    }

    // MARK: - registration

    private fun handleCreate() {
        val request = PendingIntentHandler.retrieveProviderCreateCredentialRequest(intent)
        if (request == null) {
            fail("the registration request was missing")
            return
        }
        if (!isBrowser(request.callingAppInfo)) return

        val requestJson = publicKeyRequestJson(request)
        if (requestJson == null) {
            fail("MFA only stores passkeys")
            return
        }

        val details = RegistrationDetails.from(requestJson)
        if (details == null) {
            fail("the registration request named no relying party or user")
            return
        }

        lifecycleScope.launch {
            val confirmed = Biometrics.authenticate(
                this@PasskeyActivity,
                title = getString(R.string.passkey_create_title),
                subtitle = details.relyingPartyName ?: details.relyingParty,
            )
            if (confirmed !is Biometrics.Outcome.Succeeded) {
                fail("the user did not confirm")
                return@launch
            }

            try {
                // Opened for writing: a registration adds a key, and the file
                // has to be on disk before the relying party is told anything.
                // It stores the public key the instant it sees the response,
                // and a private key we never wrote is an account the user can
                // no longer get into.
                val store = VaultStore(this@PasskeyActivity)
                val file = store.read() ?: run {
                    // A site asking before the user has ever opened MFA.
                    // Creating a vault here would make one with no lock
                    // settings and no sync, behind their back.
                    fail("open MFA once before creating a passkey")
                    return@launch
                }
                val secrets = KeystoreSecrets(this@PasskeyActivity)
                val key = secrets.dataKey() ?: run {
                    fail("the vault key is not available")
                    return@launch
                }
                // Read before the vault is opened, so a missing credential key
                // fails without having written anything. Not minted here: the
                // app mints on every vault open, and a second path that minted
                // on demand could mint a different key.
                val credentialKey = secrets.credentialKey() ?: run {
                    fail("open MFA once before creating a passkey")
                    return@launch
                }

                val response = VaultHandle.open(key, file).use { vault ->
                    val registration = vault.createPasskey(
                        PasskeyRequest(
                            rpId = details.relyingParty,
                            rpName = details.relyingPartyName,
                            userHandle = details.userHandle,
                            userName = details.userName,
                            userDisplayName = details.userDisplayName,
                        ),
                        credentialKey = credentialKey,
                        userVerified = true,
                        nowMs = System.currentTimeMillis(),
                    )
                    store.write(vault.seal())
                    registrationJson(registration.credentialId, registration.attestationObject)
                }

                val result = Intent()
                PendingIntentHandler.setCreateCredentialResponse(
                    result,
                    CreatePublicKeyCredentialResponse(response),
                )
                finishWith(result)
            } catch (error: Throwable) {
                fail("MFA could not save the passkey", error)
            }
        }
    }

    // MARK: - signing in

    private fun handleGet() {
        val request = PendingIntentHandler.retrieveProviderGetCredentialRequest(intent)
        val credentialId = intent.getByteArrayExtra(EXTRA_CREDENTIAL_ID)
        if (request == null || credentialId == null) {
            fail("the sign-in request was missing")
            return
        }
        if (!isBrowser(request.callingAppInfo)) return

        val option = request.credentialOptions
            .filterIsInstance<androidx.credentials.GetPublicKeyCredentialOption>()
            .firstOrNull()
        if (option == null) {
            fail("MFA only provides passkeys")
            return
        }

        // The browser built the client data and checked its origin against the
        // relying party. We sign the hash, and never see what is in it.
        val clientDataHash = option.clientDataHash ?: run {
            fail("the request carried no client data hash")
            return
        }

        val key: ByteArray
        val file: ByteArray
        val site: String?
        try {
            file = VaultStore(this).read() ?: run {
                fail("there is no vault on this device")
                return
            }
            key = KeystoreSecrets(this).dataKey() ?: run {
                fail("the vault key is not available")
                return
            }
            // The passkey was picked for the site in an earlier request, and
            // this one can name another. The prompt shows what will sign.
            site = VaultHandle.open(key, file)
                .use { it.passkeysFor(relyingPartyOf(option.requestJson).orEmpty()) }
                .firstOrNull { it.credentialId.contentEquals(credentialId) }
                ?.rpId
        } catch (error: Throwable) {
            fail("MFA could not sign in", error)
            return
        }
        if (site == null) {
            fail("the request names another site than the passkey", isRefused = true)
            return
        }

        lifecycleScope.launch {
            val confirmed = Biometrics.authenticate(
                this@PasskeyActivity,
                title = getString(R.string.passkey_sign_in_title),
                subtitle = site,
            )
            if (confirmed !is Biometrics.Outcome.Succeeded) {
                fail("the user did not confirm")
                return@launch
            }

            try {
                // Only reached after the biometric prompt above. This is the
                // one place in the provider that reads the credential key;
                // `MfaCredentialProviderService`, which lists without any
                // window to prompt in, never does.
                val credentialKey = KeystoreSecrets(this@PasskeyActivity).credentialKey() ?: run {
                    fail("the passkey key is not available")
                    return@launch
                }

                // No write afterwards: signing changes nothing, because the
                // signature counter is always zero. See `mfa_core::passkey`.
                val json = VaultHandle.open(key, file).use { vault ->
                    val assertion =
                        vault.signPasskey(credentialId, credentialKey, clientDataHash, true)
                    assertionJson(assertion)
                }

                val result = Intent()
                PendingIntentHandler.setGetCredentialResponse(
                    result,
                    androidx.credentials.GetCredentialResponse(PublicKeyCredential(json)),
                )
                finishWith(result)
            } catch (error: Throwable) {
                fail("MFA could not sign in", error)
            }
        }
    }

    // MARK: - the WebAuthn JSON the system expects back

    /**
     * A registration response, as WebAuthn JSON.
     *
     * Base64URL without padding throughout, which is what WebAuthn's
     * `base64url` means and what the relying party's own library will decode.
     * Standard Base64 here parses as "not a credential" at the far end, with
     * nothing in the error to say why.
     */
    private fun registrationJson(credentialId: ByteArray, attestationObject: ByteArray): String {
        val id = b64url(credentialId)
        return JSONObject().apply {
            put("id", id)
            put("rawId", id)
            put("type", "public-key")
            put("authenticatorAttachment", "platform")
            put("clientExtensionResults", JSONObject())
            put(
                "response",
                JSONObject().apply {
                    put("attestationObject", b64url(attestationObject))
                    // The browser supplied the client data and knows it; it is
                    // echoed here because the shape requires the field.
                    put("clientDataJSON", "")
                    put("transports", org.json.JSONArray(listOf("internal", "hybrid")))
                },
            )
        }.toString()
    }

    private fun assertionJson(assertion: com.zeyanlin.mfa.core.PasskeyAssertion): String {
        val id = b64url(assertion.credentialId)
        return JSONObject().apply {
            put("id", id)
            put("rawId", id)
            put("type", "public-key")
            put("authenticatorAttachment", "platform")
            put("clientExtensionResults", JSONObject())
            put(
                "response",
                JSONObject().apply {
                    put("authenticatorData", b64url(assertion.authenticatorData))
                    put("signature", b64url(assertion.signature))
                    put("userHandle", b64url(assertion.userHandle))
                    put("clientDataJSON", "")
                },
            )
        }.toString()
    }

    private fun b64url(bytes: ByteArray): String =
        Base64.encodeToString(bytes, Base64.URL_SAFE or Base64.NO_WRAP or Base64.NO_PADDING)

    // MARK: - plumbing

    /**
     * Whether a browser on the list asks for a website. Refuses when not.
     *
     * The system passes on whatever site and hash an app names, so nobody
     * else checks this.
     */
    private fun isBrowser(caller: CallingAppInfo): Boolean {
        val origin = runCatching {
            caller.getOrigin(assets.open(PRIVILEGED_APPS).bufferedReader().use { it.readText() })
        }
        if (origin.getOrNull() != null) return true
        fail("the caller is not a browser on the list", origin.exceptionOrNull(), isRefused = true)
        return false
    }

    private fun publicKeyRequestJson(request: ProviderCreateCredentialRequest): String? =
        (request.callingRequest as? androidx.credentials.CreatePublicKeyCredentialRequest)
            ?.requestJson

    private fun finishWith(result: Intent) {
        setResult(Activity.RESULT_OK, result)
        finish()
    }

    /**
     * Ends the request with a failure the system understands.
     *
     * The message goes to the log, not to the user: the system shows its own
     * wording, and ours could say which accounts exist on this device.
     */
    private fun fail(reason: String, cause: Throwable? = null, isRefused: Boolean = false) {
        android.util.Log.w(TAG, reason, cause)
        val result = Intent()
        when (intent.getStringExtra(EXTRA_ACTION)) {
            ACTION_CREATE -> PendingIntentHandler.setCreateCredentialException(
                result,
                if (isRefused) CreatePublicKeyCredentialDomException(SecurityError(), reason)
                else CreateCredentialUnknownException(reason),
            )
            else -> PendingIntentHandler.setGetCredentialException(
                result,
                if (isRefused) GetPublicKeyCredentialDomException(SecurityError(), reason)
                else GetCredentialUnknownException(reason),
            )
        }
        setResult(Activity.RESULT_OK, result)
        finish()
    }

    /** What a registration request says about the site and the account. */
    private data class RegistrationDetails(
        val relyingParty: String,
        val relyingPartyName: String?,
        val userHandle: ByteArray,
        val userName: String,
        val userDisplayName: String?,
    ) {
        companion object {
            /**
             * Pulls the five fields out of the request, or `null`.
             *
             * The only place this app reads JSON a website wrote. It never
             * panics — a malformed request is `null`, which becomes a clean
             * failure — and it interprets nothing beyond these fields.
             */
            fun from(requestJson: String): RegistrationDetails? = try {
                val json = JSONObject(requestJson)
                val rp = json.getJSONObject("rp")
                val user = json.getJSONObject("user")
                val relyingParty = rp.getString("id")
                val handle = Base64.decode(
                    user.getString("id"),
                    Base64.URL_SAFE or Base64.NO_WRAP or Base64.NO_PADDING,
                )
                if (relyingParty.isEmpty() || handle.isEmpty()) null
                else RegistrationDetails(
                    relyingParty = relyingParty,
                    relyingPartyName = rp.optString("name").ifEmpty { null },
                    userHandle = handle,
                    userName = user.optString("name"),
                    userDisplayName = user.optString("displayName").ifEmpty { null },
                )
            } catch (error: Throwable) {
                null
            }
        }
    }

    companion object {
        const val ACTION_CREATE = "com.zeyanlin.mfa.passkey.CREATE"
        const val ACTION_GET = "com.zeyanlin.mfa.passkey.GET"

        private const val EXTRA_ACTION = "action"
        private const val EXTRA_CREDENTIAL_ID = "credential_id"
        private const val PRIVILEGED_APPS = "privileged-apps.json"
        private const val TAG = "MfaPasskey"

        /**
         * A PendingIntent into this activity.
         *
         * `FLAG_MUTABLE` is required, not optional: the system writes the
         * request into the intent before launching it, and an immutable one
         * arrives with nothing in it.
         *
         * `requestId` has to differ between the two actions and between
         * credentials. Two PendingIntents that differ only in their extras and
         * share a request code are the same PendingIntent, and the second
         * silently reuses the first one's extras.
         */
        fun intentFor(
            context: Context,
            action: String,
            requestId: Int,
            credentialId: ByteArray? = null,
        ): PendingIntent {
            val intent = Intent(context, PasskeyActivity::class.java).apply {
                putExtra(EXTRA_ACTION, action)
                credentialId?.let { putExtra(EXTRA_CREDENTIAL_ID, it) }
            }
            // One code per credential, so two accounts at the same site do not
            // collapse into one PendingIntent that always signs with the first.
            val code = requestId * 31 + (credentialId?.contentHashCode() ?: 0)
            return PendingIntent.getActivity(
                context,
                code,
                intent,
                PendingIntent.FLAG_MUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )
        }
    }
}
