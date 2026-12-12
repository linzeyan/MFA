package com.zeyanlin.mfa.ui

import android.os.Build
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.zeyanlin.mfa.core.PasskeyView
import java.text.DateFormat
import java.util.Date

/**
 * The passkeys the vault holds.
 *
 * Not a screen for *using* them: a passkey cannot be read out and typed, and
 * signing in happens through the system's own chooser and
 * `MfaCredentialProviderService`. This is for knowing what exists and being
 * able to get rid of one, which is the whole of what a user can do with a
 * credential they never see.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PasskeyScreen(model: AppViewModel, onBack: () -> Unit) {
    var passkeys by remember { mutableStateOf(model.passkeys()) }
    var pendingDeletion by remember { mutableStateOf<PasskeyView?>(null) }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Passkeys") },
                navigationIcon = { TextButton(onClick = onBack) { Text("Back") } },
            )
        },
    ) { padding ->
        LazyColumn(Modifier.fillMaxSize().padding(padding)) {
            if (!isSupported) {
                item {
                    Column(Modifier.padding(16.dp)) {
                        Text("This device cannot use passkeys", style = MaterialTheme.typography.titleSmall)
                        // Said rather than hidden: the passkeys are really in
                        // the vault and really sync, and a screen that just
                        // showed an empty list here would be a lie.
                        Text(
                            "Android 14 or newer is needed to offer passkeys to apps and " +
                                "websites. Passkeys in your vault still sync to this " +
                                "device, and your other devices can use them.",
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                    HorizontalDivider()
                }
            }

            if (passkeys.isEmpty()) {
                item {
                    Column(Modifier.padding(16.dp)) {
                        Text("No passkeys yet.", style = MaterialTheme.typography.bodyLarge)
                        // There is no button here that creates one, and a
                        // screen with no explanation reads as broken rather
                        // than as empty.
                        Text(
                            "Passkeys are created by websites, not here. When a site " +
                                "offers to create one, choose MFA.",
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                }
            }

            items(passkeys, key = { it.id }) { passkey ->
                ListItem(
                    headlineContent = {
                        Text(passkey.userName.ifEmpty { passkey.rpId })
                    },
                    supportingContent = {
                        Text("${passkey.rpId} · added ${added(passkey)}")
                    },
                    trailingContent = {
                        TextButton(onClick = { pendingDeletion = passkey }) { Text("Delete") }
                    },
                )
                HorizontalDivider()
            }
        }
    }

    pendingDeletion?.let { doomed ->
        AlertDialog(
            onDismissRequest = { pendingDeletion = null },
            title = { Text("Delete this passkey?") },
            text = {
                Text(
                    "You will no longer be able to sign in to ${doomed.rpId} with it " +
                        "from any of your devices. This cannot be undone.",
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    model.deletePasskey(doomed.id)
                    passkeys = model.passkeys()
                    pendingDeletion = null
                }) { Text("Delete") }
            },
            dismissButton = {
                TextButton(onClick = { pendingDeletion = null }) { Text("Cancel") }
            },
        )
    }
}

/**
 * Whether this device can be a passkey provider at all.
 *
 * API 34. Not a capability check on the Credential Manager — the class that
 * would answer it does not exist below 34 either.
 */
private val isSupported: Boolean
    get() = Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE

private fun added(passkey: PasskeyView): String =
    DateFormat.getDateInstance(DateFormat.MEDIUM).format(Date(passkey.createdAtMs))
