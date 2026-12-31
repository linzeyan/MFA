package com.zeyanlin.mfa

import android.content.Intent
import android.os.Bundle
import android.view.WindowManager
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.lifecycle.lifecycleScope
import com.zeyanlin.mfa.ui.AppViewModel
import com.zeyanlin.mfa.ui.MfaApp
import com.zeyanlin.mfa.ui.theme.MfaTheme
import androidx.appcompat.app.AppCompatActivity

/**
 * `AppCompatActivity` (a `FragmentActivity`) because `BiometricPrompt` requires one.
 *
 * Two things here that are easy to miss and matter:
 *
 * - `FLAG_SECURE` keeps the codes out of the recent-apps thumbnail and out of
 *   screenshots and screen recordings (spec §4). It is set for the whole
 *   activity rather than toggled, because toggling it races the system's own
 *   snapshot.
 * - `singleTask` plus [onNewIntent]: an `otpauth://` link from a browser or a
 *   password manager should reach the running app, not start a second copy of
 *   it.
 */
class MainActivity : AppCompatActivity() {

    private val model: AppViewModel by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.setFlags(WindowManager.LayoutParams.FLAG_SECURE,
                        WindowManager.LayoutParams.FLAG_SECURE)
        enableEdgeToEdge()

        val isFromRecents = intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0
        if (savedInstanceState == null && !isFromRecents) openLink(intent)

        setContent {
            MfaTheme {
                MfaApp(model = model, activity = this)
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        openLink(intent)
    }

    private fun openLink(intent: Intent) {
        intent.data?.takeIf { it.scheme.equals("otpauth", ignoreCase = true) }
            ?.let { model.openLink(it.toString()) }
    }
}
