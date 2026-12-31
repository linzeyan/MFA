package com.zeyanlin.mfa.passkey

import android.app.Application
import android.content.Intent
import android.content.pm.Signature
import android.content.pm.SigningInfo
import android.credentials.CredentialOption
import android.os.Looper
import android.service.credentials.CallingAppInfo
import android.service.credentials.CreateCredentialRequest
import android.service.credentials.CredentialProviderService
import android.service.credentials.GetCredentialRequest
import android.util.Base64
import androidx.credentials.CreatePublicKeyCredentialRequest
import androidx.credentials.GetPublicKeyCredentialOption
import com.zeyanlin.mfa.FakeKeystore
import com.zeyanlin.mfa.core.PasskeyRequest
import com.zeyanlin.mfa.core.VaultHandle
import com.zeyanlin.mfa.core.generateCredentialKey
import com.zeyanlin.mfa.core.generateDataKey
import com.zeyanlin.mfa.core.use
import com.zeyanlin.mfa.platform.KeystoreSecrets
import com.zeyanlin.mfa.platform.VaultStore
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadow.api.Shadow
import org.robolectric.shadows.ShadowBiometricPrompt
import org.robolectric.shadows.ShadowSigningInfo

/**
 * fb20261231a: any app could name a website and a hash of its own, and a
 * fingerprint later it held a signature that signs in to that website.
 *
 * The list is the one the app ships, and the browser is Firefox with its
 * published certificate, so a list that no longer reads fails here too.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class)
class PasskeyCallerTest {
    private val context = RuntimeEnvironment.getApplication()
    private val key = generateDataKey()
    private lateinit var passkey: ByteArray

    @Before
    fun a_vault_with_one_passkey() {
        FakeKeystore.install()
        val credentialKey = generateCredentialKey()
        KeystoreSecrets(context).run {
            putDataKey(key)
            putCredentialKey(credentialKey)
        }
        VaultHandle.create(key).use { vault ->
            val request = PasskeyRequest("bank.example", null, byteArrayOf(1), "alice", null)
            passkey = vault.createPasskey(request, credentialKey, true, 1).credentialId
            VaultStore(context).write(vault.seal())
        }
    }

    @Test
    fun regression_fb20261231a_an_app_that_names_no_origin_gets_nothing_signed() {
        val answer = signIn(caller("com.example.ordinary", OTHER_CERTIFICATE, origin = null))

        assertRefused(answer, CredentialProviderService.EXTRA_GET_CREDENTIAL_EXCEPTION)
        assertNull("asked for a fingerprint", answer.prompt)
    }

    @Test
    fun regression_fb20261231a_an_app_outside_the_list_cannot_claim_an_origin() {
        // Any app may hold the permission to set an origin.
        for (name in listOf("com.example.ordinary", FIREFOX)) {
            val answer = signIn(caller(name, OTHER_CERTIFICATE, "https://bank.example"))

            assertRefused(answer, CredentialProviderService.EXTRA_GET_CREDENTIAL_EXCEPTION)
            assertNull("asked for a fingerprint", answer.prompt)
        }
    }

    @Test
    fun a_browser_in_the_list_signs_after_the_fingerprint() {
        // Another origin than the site: a related origin the browser allowed.
        val answer = signIn(caller(FIREFOX, firefoxCertificate(), "https://bank-login.example"))

        assertEquals("bank.example", answer.prompt)
        assertNull(exceptionIn(answer))
        val credential = answer.result.getParcelableExtra(
            CredentialProviderService.EXTRA_GET_CREDENTIAL_RESPONSE,
            android.credentials.GetCredentialResponse::class.java,
        )!!.credential
        val json = JSONObject(credential.data.getString("androidx.credentials.BUNDLE_KEY_AUTHENTICATION_RESPONSE_JSON")!!)
        assertEquals(b64url(passkey), json.getString("id"))
        assertTrue(json.getJSONObject("response").getString("signature").isNotEmpty())
    }

    @Test
    fun regression_fb20261231a_the_prompt_cannot_name_another_site_than_the_passkey() {
        val answer = signIn(
            caller(FIREFOX, firefoxCertificate(), "https://coffee.example"),
            asksFor = "coffee.example",
        )

        assertRefused(answer, CredentialProviderService.EXTRA_GET_CREDENTIAL_EXCEPTION)
        assertNull("the prompt named a site", answer.prompt)
    }

    @Test
    fun regression_fb20261231a_only_a_browser_in_the_list_can_register() {
        for (stranger in listOf(
            caller("com.example.ordinary", OTHER_CERTIFICATE, origin = null),
            caller("com.example.ordinary", OTHER_CERTIFICATE, "https://shop.example"),
        )) {
            val answer = register(stranger)
            assertRefused(answer, CredentialProviderService.EXTRA_CREATE_CREDENTIAL_EXCEPTION)
            assertNull("asked for a fingerprint", answer.prompt)
        }
        assertEquals(1, savedPasskeys())

        val answer = register(caller(FIREFOX, firefoxCertificate(), "https://shop.example"))
        assertNotNull(answer.prompt)
        assertTrue(answer.result.hasExtra(CredentialProviderService.EXTRA_CREATE_CREDENTIAL_RESPONSE))
        assertEquals(2, savedPasskeys())
    }

    private class Answer(val prompt: String?, val result: Intent)

    /** A request for the `bank.example` passkey, naming [asksFor] the second time. */
    private fun signIn(caller: CallingAppInfo, asksFor: String = "bank.example"): Answer {
        val option = GetPublicKeyCredentialOption("""{"challenge":"AAAA","rpId":"$asksFor"}""", ByteArray(32) { 7 })
        val framework = CredentialOption.Builder(option.type, option.requestData, option.candidateQueryData).build()
        return answer(
            intentFor(PasskeyActivity.ACTION_GET, passkey).putExtra(
                CredentialProviderService.EXTRA_GET_CREDENTIAL_REQUEST,
                GetCredentialRequest(caller, listOf(framework)),
            ),
        )
    }

    private fun register(caller: CallingAppInfo): Answer {
        val request = CreatePublicKeyCredentialRequest(
            """{"rp":{"id":"shop.example","name":"Shop"},"user":{"id":"AQ","name":"alice","displayName":"Alice"},""" +
                """"challenge":"AAAA","pubKeyCredParams":[{"type":"public-key","alg":-7}]}""",
            ByteArray(32) { 7 },
        )
        return answer(
            intentFor(PasskeyActivity.ACTION_CREATE, null).putExtra(
                CredentialProviderService.EXTRA_CREATE_CREDENTIAL_REQUEST,
                CreateCredentialRequest(caller, request.type, request.credentialData),
            ),
        )
    }

    private fun intentFor(action: String, credentialId: ByteArray?): Intent =
        shadowOf(PasskeyActivity.intentFor(context, action, 1, credentialId)).savedIntent

    /** Launches the activity and touches the sensor whenever it asks. */
    private fun answer(intent: Intent): Answer {
        val activity = Robolectric.buildActivity(PasskeyActivity::class.java, intent).setup().get()
        shadowOf(Looper.getMainLooper()).idle()
        val prompt = ShadowBiometricPrompt.getCurrentPrompt()?.subtitle?.toString()
        if (prompt != null) {
            ShadowBiometricPrompt.authenticateCurrentSessionSuccessfully()
            shadowOf(Looper.getMainLooper()).idle()
        }
        assertTrue("the caller was left waiting", activity.isFinishing)
        return Answer(prompt, shadowOf(activity).resultIntent)
    }

    private fun caller(name: String, certificate: ByteArray, origin: String?): CallingAppInfo {
        val signer = SigningInfo()
        Shadow.extract<ShadowSigningInfo>(signer).setSignatures(arrayOf(Signature(certificate)))
        return CallingAppInfo(name, signer, origin)
    }

    private fun assertRefused(answer: Answer, exception: String) {
        for (response in listOf(
            CredentialProviderService.EXTRA_GET_CREDENTIAL_RESPONSE,
            CredentialProviderService.EXTRA_CREATE_CREDENTIAL_RESPONSE,
        )) {
            assertFalse("answered with $response after asking for ${answer.prompt}", answer.result.hasExtra(response))
        }
        assertTrue(answer.result.hasExtra(exception))
        assertTrue(exceptionIn(answer)!!, exceptionIn(answer)!!.endsWith("TYPE_SECURITY_ERROR"))
    }

    private fun exceptionIn(answer: Answer): String? =
        answer.result.getSerializableExtra(
            CredentialProviderService.EXTRA_GET_CREDENTIAL_EXCEPTION,
            android.credentials.GetCredentialException::class.java,
        )?.type ?: answer.result.getSerializableExtra(
            CredentialProviderService.EXTRA_CREATE_CREDENTIAL_EXCEPTION,
            android.credentials.CreateCredentialException::class.java,
        )?.type

    private fun savedPasskeys() =
        VaultHandle.open(key, VaultStore(context).read()!!).use { it.passkeyCount().toInt() }

    private fun b64url(bytes: ByteArray) =
        Base64.encodeToString(bytes, Base64.URL_SAFE or Base64.NO_WRAP or Base64.NO_PADDING)

    /** From fenix-162.0.2 on archive.mozilla.org. */
    private fun firefoxCertificate() = javaClass.getResourceAsStream("/firefox-release.der")!!.readBytes()

    private companion object {
        const val FIREFOX = "org.mozilla.firefox"
        val OTHER_CERTIFICATE = byteArrayOf(1, 2, 3)
    }
}
