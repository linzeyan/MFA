package com.zeyanlin.mfa.ui

import android.app.Application
import android.app.KeyguardManager
import androidx.fragment.app.FragmentActivity
import com.zeyanlin.mfa.platform.Biometrics
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeoutOrNull
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class)
class AppLockTest {
    private val activity = Robolectric.buildActivity(FragmentActivity::class.java).create().get()

    private fun screenLock(isSet: Boolean) =
        shadowOf(activity.getSystemService(KeyguardManager::class.java)).setIsDeviceSecure(isSet)

    /** The lock is on by default, so without this the vault could never be opened there. */
    @Test
    fun a_phone_without_a_screen_lock_can_still_open_the_app() {
        screenLock(false)

        val outcome = runBlocking {
            withTimeoutOrNull(5_000) { Biometrics.authorize(activity, "title", "subtitle") }
        }

        assertEquals(Biometrics.Outcome.Succeeded, outcome)
    }

    @Test
    fun a_phone_with_a_screen_lock_is_asked_for_it() {
        screenLock(true)

        assertNotEquals(Biometrics.Capability.None, Biometrics.capability(activity))
    }

    /** Locking right after a file is chosen would throw the choice away. */
    @Test
    fun choosing_a_file_gets_more_time_than_leaving_the_app() {
        assertEquals(0, lockAfterSeconds(0, wasPickingFile = false))
        assertEquals(30, lockAfterSeconds(30, wasPickingFile = false))
        assertEquals(300, lockAfterSeconds(0, wasPickingFile = true))
        assertEquals(600, lockAfterSeconds(600, wasPickingFile = true))
    }
}
