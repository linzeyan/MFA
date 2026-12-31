package com.zeyanlin.mfa.ui

import android.app.Application
import android.app.KeyguardManager
import android.content.Intent
import android.net.Uri
import android.os.Looper
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.lifecycle.ViewModelProvider
import com.zeyanlin.mfa.FakeKeystore
import com.zeyanlin.mfa.MainActivity
import com.zeyanlin.mfa.core.LockConfig
import com.zeyanlin.mfa.core.VaultHandle
import com.zeyanlin.mfa.core.generateDataKey
import com.zeyanlin.mfa.core.use
import com.zeyanlin.mfa.platform.KeystoreSecrets
import com.zeyanlin.mfa.platform.LockPreferences
import com.zeyanlin.mfa.platform.VaultStore
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowBiometricPrompt

/**
 * fb20261231b: a web page could put an account in the vault with an
 * `otpauth://` link, under a name the user already trusted, without asking.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class)
class SetupLinkTest {
    @get:Rule
    val compose = createEmptyComposeRule()

    private val context = RuntimeEnvironment.getApplication()
    private val key = generateDataKey()

    @Before
    fun an_empty_vault() {
        // It keeps the first test's application, and the ones after would open that vault.
        ViewModelProvider.AndroidViewModelFactory::class.java.getDeclaredField("_instance")
            .apply { isAccessible = true }
            .set(null, null)
        FakeKeystore.install()
        KeystoreSecrets(context).putDataKey(key)
        saveVault(isLocked = false)
    }

    @Test
    fun regression_fb20261231b_a_link_adds_nothing_until_the_user_agrees() {
        Robolectric.buildActivity(MainActivity::class.java, link).setup()
        settle()

        assertEquals("added without asking", 0, savedAccounts())
        compose.onNodeWithText(QUESTION).assertIsDisplayed()
        compose.onNodeWithText("GitHub", substring = true).assertIsDisplayed()
        compose.onNodeWithText("ricky", substring = true).assertIsDisplayed()

        compose.onNodeWithText("Add").performClick()
        settle()
        compose.onNodeWithText(QUESTION).assertDoesNotExist()
        assertEquals(1, savedAccounts())
    }

    @Test
    fun regression_fb20261231b_an_open_app_asks_as_soon_as_the_link_arrives() {
        val activity = Robolectric.buildActivity(MainActivity::class.java).setup()
        settle()

        activity.newIntent(link)
        settle()

        compose.onNodeWithText(QUESTION).assertIsDisplayed()
        assertEquals(0, savedAccounts())
    }

    @Test
    fun a_link_that_arrives_while_locked_asks_after_the_unlock() {
        saveVault(isLocked = true)
        shadowOf(context.getSystemService(KeyguardManager::class.java)).setIsDeviceSecure(true)

        Robolectric.buildActivity(MainActivity::class.java, link).setup()
        settle()
        compose.onNodeWithText(QUESTION).assertDoesNotExist()

        ShadowBiometricPrompt.authenticateCurrentSessionSuccessfully()
        settle()
        assertEquals("added without asking", 0, savedAccounts())
        compose.onNodeWithText(QUESTION).assertIsDisplayed()
    }

    @Test
    fun a_link_the_user_turned_down_is_not_asked_about_again() {
        val activity = Robolectric.buildActivity(MainActivity::class.java, link).setup()
        settle()
        compose.onNodeWithText("Cancel").performClick()
        settle()
        compose.onNodeWithText(QUESTION).assertDoesNotExist()

        // Changing the language does this, with the same intent.
        activity.recreate()
        settle()
        compose.onNodeWithText(QUESTION).assertDoesNotExist()
        assertEquals(0, savedAccounts())
    }

    @Test
    fun opening_the_app_from_recents_does_not_ask_again() {
        link.addFlags(Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY)
        Robolectric.buildActivity(MainActivity::class.java, link).setup()
        settle()

        compose.onNodeWithText(QUESTION).assertDoesNotExist()
        assertEquals(0, savedAccounts())
    }

    @Test
    fun a_link_that_does_not_read_says_so_and_asks_nothing() {
        link.data = Uri.parse("otpauth://totp/GitHub:ricky")
        Robolectric.buildActivity(MainActivity::class.java, link).setup()
        settle()

        compose.onNodeWithText("Could not add that account").assertIsDisplayed()
        compose.onNodeWithText(QUESTION).assertDoesNotExist()
    }

    private fun settle() {
        shadowOf(Looper.getMainLooper()).idle()
        compose.waitForIdle()
    }

    private val link = Intent(
        Intent.ACTION_VIEW,
        Uri.parse("otpauth://totp/GitHub:ricky?secret=JBSWY3DPEHPK3PXP&issuer=GitHub"),
        context,
        MainActivity::class.java,
    )

    private fun saveVault(isLocked: Boolean) {
        LockPreferences(context).isLockEnabled = isLocked
        VaultHandle.create(key).use { vault ->
            vault.setLockConfig(LockConfig(isLocked, 30u), 1)
            VaultStore(context).write(vault.seal())
        }
    }

    private fun savedAccounts() =
        VaultHandle.open(key, VaultStore(context).read()!!).use { it.count().toInt() }

    private companion object {
        const val QUESTION = "Add this account?"
    }
}
