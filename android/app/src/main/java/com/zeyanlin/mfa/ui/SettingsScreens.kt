package com.zeyanlin.mfa.ui

import android.graphics.Bitmap
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.fragment.app.FragmentActivity
import com.google.zxing.BarcodeFormat
import com.google.zxing.EncodeHintType
import com.google.zxing.qrcode.QRCodeWriter
import com.google.zxing.qrcode.decoder.ErrorCorrectionLevel
import com.zeyanlin.mfa.core.LockConfig
import com.zeyanlin.mfa.core.Preferences
import com.zeyanlin.mfa.core.SortMode
import com.zeyanlin.mfa.core.SyncKind
import com.zeyanlin.mfa.core.SyncTargetView
import com.zeyanlin.mfa.core.libraryVersion
import com.zeyanlin.mfa.platform.Biometrics
import kotlinx.coroutines.launch
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.Alignment
import androidx.compose.material3.RadioButton
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.Row
import androidx.core.os.LocaleListCompat
import androidx.appcompat.app.AppCompatDelegate
import com.zeyanlin.mfa.R
import androidx.compose.ui.res.stringResource

/** Settings. Everything here lives in the vault, so it travels to the other devices. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SettingsScreen(
    model: AppViewModel,
    onBack: () -> Unit,
    onSync: () -> Unit,
    onBackup: () -> Unit,
    onPasskeys: () -> Unit,
) {
    var lock by remember { mutableStateOf(model.lockConfig()) }
    var preferences by remember { mutableStateOf(model.preferences()) }
    var isConfirmingReset by remember { mutableStateOf(false) }

    LaunchedEffect(Unit) {
        lock = model.lockConfig()
        preferences = model.preferences()
    }

    Scaffold(topBar = { TopAppBar(title = { Text(stringResource(R.string.settings_title)) }, navigationIcon = { BackButton(onBack) }) }) { padding ->
        Column(
            modifier = Modifier.fillMaxSize().padding(padding).verticalScroll(rememberScrollState()),
        ) {
            lock?.let { current ->
                ListItem(
                    headlineContent = { Text(stringResource(R.string.settings_lock)) },
                    supportingContent = {
                        Text(stringResource(R.string.settings_lock_desc))
                    },
                    trailingContent = {
                        Switch(
                            checked = current.biometricEnabled,
                            onCheckedChange = {
                                val updated = current.copy(biometricEnabled = it)
                                lock = updated
                                model.setLockConfig(updated)
                            },
                        )
                    },
                )

                if (current.biometricEnabled) {
                    SecondsChoice(
                        label = stringResource(R.string.settings_lock_after),
                        options = listOf(0, 30, 60, 300),
                        selected = current.backgroundTimeoutSecs.toInt(),
                    ) { seconds ->
                        val updated = current.copy(backgroundTimeoutSecs = seconds.toUInt())
                        lock = updated
                        model.setLockConfig(updated)
                    }
                }

            }

            HorizontalDivider()

            preferences?.let { current ->
                SecondsChoice(
                    label = stringResource(R.string.settings_clear_clipboard),
                    options = listOf(15, 30, 60),
                    selected = current.clipboardClearSecs.toInt(),
                ) { seconds ->
                    val updated = current.copy(clipboardClearSecs = seconds.toUInt())
                    preferences = updated
                    model.setPreferences(updated)
                }
                ListItem(
                    headlineContent = { Text(stringResource(R.string.settings_order)) },
                    supportingContent = {
                        Text(
                            stringResource(
                                if (current.sort == SortMode.MANUAL) R.string.settings_order_manual
                                else R.string.settings_order_issuer,
                            ),
                        )
                    },
                    modifier = Modifier.clickableRow {
                        val updated = current.copy(
                            sort = if (current.sort == SortMode.MANUAL) SortMode.ISSUER_ASC
                                   else SortMode.MANUAL,
                        )
                        preferences = updated
                        model.setPreferences(updated)
                    },
                )
            }

            HorizontalDivider()
            LanguageRow()

            HorizontalDivider()
            ListItem(headlineContent = { Text(stringResource(R.string.settings_sync)) }, modifier = Modifier.clickableRow(onSync))
            ListItem(headlineContent = { Text(stringResource(R.string.settings_backup)) }, modifier = Modifier.clickableRow(onBackup))

            HorizontalDivider()
            ListItem(
                headlineContent = { Text(stringResource(R.string.settings_passkeys)) },
                supportingContent = {
                    Text(stringResource(R.string.settings_passkeys_desc))
                },
                modifier = Modifier.clickableRow(onPasskeys),
            )

            HorizontalDivider()
            ListItem(
                headlineContent = { Text(stringResource(R.string.settings_delete_all)) },
                supportingContent = { Text(stringResource(R.string.settings_version, libraryVersion())) },
                modifier = Modifier.clickableRow { isConfirmingReset = true },
            )
        }
    }

    if (isConfirmingReset) {
        AlertDialog(
            onDismissRequest = { isConfirmingReset = false },
            title = { Text(stringResource(R.string.settings_delete_all_title)) },
            text = {
                Text(stringResource(R.string.settings_delete_all_body))
            },
            confirmButton = {
                TextButton(onClick = {
                    model.resetEverything()
                    isConfirmingReset = false
                }) { Text(stringResource(R.string.common_delete)) }
            },
            dismissButton = {
                TextButton(onClick = { isConfirmingReset = false }) { Text(stringResource(R.string.common_cancel)) }
            },
        )
    }
}

@Composable
private fun SecondsChoice(
    label: String,
    options: List<Int>,
    selected: Int,
    onSelect: (Int) -> Unit,
) {
    ListItem(
        headlineContent = { Text(label) },
        supportingContent = {
            androidx.compose.foundation.layout.Row(
                horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                options.forEach { seconds ->
                    TextButton(onClick = { onSelect(seconds) }) {
                        Text(
                            if (seconds == 0) stringResource(R.string.settings_immediately)
                            else stringResource(R.string.settings_seconds, seconds),
                            color = if (seconds == selected) MaterialTheme.colorScheme.primary
                                    else MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            }
        },
    )
}

/** Sync targets (spec §3). Several can be on at once. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SyncSettingsScreen(model: AppViewModel, onBack: () -> Unit) {
    val state by model.state.collectAsState()
    var targets by remember { mutableStateOf(model.syncTargets()) }
    var editing by remember { mutableStateOf<SyncTargetView?>(null) }
    var isAdding by remember { mutableStateOf(false) }
    var passwordPrompt by remember { mutableStateOf<PasswordPurpose?>(null) }

    Scaffold(topBar = { TopAppBar(title = { Text(stringResource(R.string.sync_title)) }, navigationIcon = { BackButton(onBack) }) }) { padding ->
        Column(
            modifier = Modifier.fillMaxSize().padding(padding).verticalScroll(rememberScrollState()),
        ) {
            if (!state.hasSyncKey) {
                ListItem(
                    headlineContent = { Text(stringResource(R.string.sync_start)) },
                    supportingContent = {
                        Text(stringResource(R.string.sync_start_desc))
                    },
                    modifier = Modifier.clickableRow(model::createSyncSet),
                )
                ListItem(
                    headlineContent = { Text(stringResource(R.string.sync_join)) },
                    modifier = Modifier.clickableRow { passwordPrompt = PasswordPurpose.JOIN },
                )
                HorizontalDivider()
            }

            targets.forEach { target ->
                ListItem(
                    headlineContent = { Text(target.label) },
                    supportingContent = {
                        Text(stringResource(R.string.sync_target_line, describe(target.kind), target.location))
                    },
                    trailingContent = { if (!target.enabled) Text(stringResource(R.string.common_off)) },
                    modifier = Modifier.clickableRow { editing = target },
                )
            }
            ListItem(
                headlineContent = { Text(stringResource(R.string.sync_add_target)) },
                modifier = Modifier.clickableRow { isAdding = true },
            )

            Text(
                stringResource(R.string.sync_privacy),
                style = MaterialTheme.typography.bodySmall,
                modifier = Modifier.padding(16.dp),
            )

            if (state.hasSyncKey && targets.isNotEmpty()) {
                HorizontalDivider()
                ListItem(
                    headlineContent = { Text(stringResource(R.string.sync_now)) },
                    modifier = Modifier.clickableRow(model::syncNow),
                )
                ListItem(
                    headlineContent = { Text(stringResource(R.string.sync_publish_key)) },
                    supportingContent = {
                        Text(stringResource(R.string.sync_publish_key_desc))
                    },
                    modifier = Modifier.clickableRow { passwordPrompt = PasswordPurpose.PUBLISH },
                )
            }
        }
    }

    if (isAdding || editing != null) {
        SyncTargetDialog(
            model = model,
            target = editing,
            onDismiss = {
                isAdding = false
                editing = null
                targets = model.syncTargets()
            },
        )
    }

    passwordPrompt?.let { purpose ->
        SyncPasswordDialog(
            purpose = purpose,
            model = model,
            onDismiss = { passwordPrompt = null },
        )
    }
}

private enum class PasswordPurpose { JOIN, PUBLISH }

@Composable
private fun describe(kind: SyncKind) = stringResource(
    when (kind) {
        SyncKind.FOLDER -> R.string.sync_kind_folder
        SyncKind.GIT_HUB -> R.string.kind_github
        SyncKind.GIT_LAB -> R.string.kind_gitlab
        SyncKind.SERVER -> R.string.sync_kind_server
    },
)

@Composable
private fun SyncTargetDialog(
    model: AppViewModel,
    target: SyncTargetView?,
    onDismiss: () -> Unit,
) {
    var kind by remember { mutableStateOf(target?.kind ?: SyncKind.SERVER) }
    var label by remember { mutableStateOf(target?.label.orEmpty()) }
    var location by remember { mutableStateOf(target?.location.orEmpty()) }
    var token by remember { mutableStateOf("") }
    var enabled by remember { mutableStateOf(target?.enabled ?: true) }
    var folderUri by remember { mutableStateOf<Uri?>(null) }

    val pickFolder = rememberLauncherForActivityResult(
        ActivityResultContracts.OpenDocumentTree(),
    ) { uri ->
        if (uri != null) {
            folderUri = uri
            location = uri.lastPathSegment ?: "folder"
        }
    }

    val defaultLabel = describe(kind)

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(if (target == null) stringResource(R.string.sync_target_add_title) else target.label) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (target == null) {
                    androidx.compose.foundation.layout.Row(
                        horizontalArrangement = Arrangement.spacedBy(4.dp),
                    ) {
                        SyncKind.entries.forEach { option ->
                            TextButton(onClick = { kind = option }) {
                                Text(
                                    describe(option),
                                    color = if (option == kind) MaterialTheme.colorScheme.primary
                                            else MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                        }
                    }
                }

                OutlinedTextField(label, { label = it }, label = { Text(stringResource(R.string.sync_target_name)) })

                when (kind) {
                    SyncKind.FOLDER -> Button(onClick = { model.openingFilePicker(); pickFolder.launch(null) }) {
                        Text(folderUri?.lastPathSegment ?: stringResource(R.string.sync_choose_folder))
                    }
                    SyncKind.GIT_HUB -> {
                        OutlinedTextField(location, { location = it },
                                          label = { Text(stringResource(R.string.sync_repository)) },
                                          placeholder = { Text(stringResource(R.string.example_github_repo)) })
                        OutlinedTextField(token, { token = it }, label = { Text(stringResource(R.string.sync_token)) },
                                          visualTransformation = PasswordVisualTransformation(),
                                          supportingText = { Text(stringResource(R.string.sync_github_scope)) })
                    }
                    SyncKind.GIT_LAB -> {
                        OutlinedTextField(location, { location = it },
                                          label = { Text(stringResource(R.string.sync_project_id)) },
                                          placeholder = { Text(stringResource(R.string.example_gitlab_project)) })
                        OutlinedTextField(token, { token = it }, label = { Text(stringResource(R.string.sync_token)) },
                                          visualTransformation = PasswordVisualTransformation(),
                                          supportingText = { Text(stringResource(R.string.sync_gitlab_scope)) })
                    }
                    SyncKind.SERVER -> {
                        OutlinedTextField(location, { location = it },
                                          label = { Text(stringResource(R.string.sync_address)) },
                                          placeholder = { Text(stringResource(R.string.example_server)) })
                        OutlinedTextField(token, { token = it }, label = { Text(stringResource(R.string.sync_token)) },
                                          visualTransformation = PasswordVisualTransformation(),
                                          supportingText = { Text(stringResource(R.string.sync_server_token_hint)) })
                    }
                }

                androidx.compose.foundation.layout.Row(
                    verticalAlignment = androidx.compose.ui.Alignment.CenterVertically,
                ) {
                    Switch(checked = enabled, onCheckedChange = { enabled = it })
                    Text(stringResource(R.string.sync_use_target), modifier = Modifier.padding(start = 8.dp))
                }

                Text(
                    stringResource(R.string.sync_token_storage),
                    style = MaterialTheme.typography.bodySmall,
                )
            }
        },
        confirmButton = {
            TextButton(onClick = {
                model.upsertSyncTarget(
                    SyncTargetView(
                        id = target?.id.orEmpty(),
                        kind = kind,
                        label = label.ifBlank { defaultLabel },
                        location = location,
                        enabled = enabled,
                    ),
                    token = token.ifBlank { null },
                    folderUri = folderUri,
                )
                onDismiss()
            }) { Text(stringResource(R.string.common_save)) }
        },
        dismissButton = {
            androidx.compose.foundation.layout.Row {
                if (target != null) {
                    TextButton(onClick = {
                        model.removeSyncTarget(target.id)
                        onDismiss()
                    }) { Text(stringResource(R.string.common_remove)) }
                }
                TextButton(onClick = onDismiss) { Text(stringResource(R.string.common_cancel)) }
            }
        },
    )
}

@Composable
private fun SyncPasswordDialog(
    purpose: PasswordPurpose,
    model: AppViewModel,
    onDismiss: () -> Unit,
) {
    var password by remember { mutableStateOf("") }
    var problem by remember { mutableStateOf<UiText?>(null) }
    var isWorking by remember { mutableStateOf(false) }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = {
            Text(
                stringResource(
                    if (purpose == PasswordPurpose.JOIN) R.string.sync_join_title
                    else R.string.sync_publish_title,
                ),
            )
        },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(password, { password = it },
                                  label = { Text(stringResource(R.string.sync_backup_password)) },
                                  visualTransformation = PasswordVisualTransformation())
                Text(
                    stringResource(
                        if (purpose == PasswordPurpose.JOIN) R.string.sync_join_password_hint
                        else R.string.sync_publish_password_hint,
                    ),
                    style = MaterialTheme.typography.bodySmall,
                )
                problem?.let { Text(it.asString(), color = MaterialTheme.colorScheme.error) }
            }
        },
        confirmButton = {
            TextButton(
                enabled = password.length >= 8 && !isWorking,
                onClick = {
                    isWorking = true
                    val done = { failure: UiText? ->
                        isWorking = false
                        if (failure == null) onDismiss() else problem = failure
                    }
                    if (purpose == PasswordPurpose.JOIN) model.joinSyncSet(password, done)
                    else model.publishKeyFile(password, done)
                },
            ) {
                Text(
                    stringResource(
                        if (purpose == PasswordPurpose.JOIN) R.string.sync_join_action
                        else R.string.sync_publish_action,
                    ),
                )
            }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.common_cancel)) } },
    )
}

/** Encrypted backup export and import (spec §1, §5). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun BackupScreen(model: AppViewModel, activity: FragmentActivity, onBack: () -> Unit) {
    val context = LocalContext.current
    var exportPassword by remember { mutableStateOf("") }
    var exportAgain by remember { mutableStateOf("") }
    var importPassword by remember { mutableStateOf("") }
    var picked by remember { mutableStateOf<ByteArray?>(null) }
    var pending by remember { mutableStateOf<ByteArray?>(null) }
    var isWorking by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    val exportTitle = stringResource(R.string.backup_auth_title)
    val exportSubtitle = stringResource(R.string.backup_auth_subtitle)

    val save = rememberLauncherForActivityResult(
        ActivityResultContracts.CreateDocument("application/octet-stream"),
    ) { uri ->
        val bytes = pending
        pending = null
        if (uri != null && bytes != null) {
            context.contentResolver.openOutputStream(uri)?.use { it.write(bytes) }
        }
    }

    val open = rememberLauncherForActivityResult(
        ActivityResultContracts.OpenDocument(),
    ) { uri ->
        if (uri != null) {
            picked = context.contentResolver.openInputStream(uri)?.use { it.readBytes() }
        }
    }

    Scaffold(topBar = { TopAppBar(title = { Text(stringResource(R.string.backup_title)) }, navigationIcon = { BackButton(onBack) }) }) { padding ->
        Column(
            modifier = Modifier.fillMaxSize().padding(padding).padding(16.dp)
                .verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(stringResource(R.string.backup_export), style = MaterialTheme.typography.titleMedium)
            OutlinedTextField(exportPassword, { exportPassword = it },
                              label = { Text(stringResource(R.string.backup_password)) },
                              visualTransformation = PasswordVisualTransformation(),
                              modifier = Modifier.fillMaxWidth())
            OutlinedTextField(exportAgain, { exportAgain = it },
                              label = { Text(stringResource(R.string.backup_password_again)) },
                              visualTransformation = PasswordVisualTransformation(),
                              modifier = Modifier.fillMaxWidth())
            Text(
                stringResource(R.string.backup_password_rules),
                style = MaterialTheme.typography.bodySmall,
            )
            problem?.let {
                Text(
                    it,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.error,
                )
            }
            // The backup password is not a second factor here: it protects
            // the file afterwards, and whoever typed it is whoever is holding
            // an unlocked device. Exporting takes every account — and now
            // every passkey, which is a login rather than half of one — off
            // the device in one file, so it asks who is asking (spec §4,
            // question 10).
            Button(
                enabled = exportPassword.length >= 8 && exportPassword == exportAgain && !isWorking,
                onClick = {
                    scope.launch {
                        isWorking = true
                        problem = null
                        when (
                            val outcome = Biometrics.authorize(
                                activity,
                                title = exportTitle,
                                subtitle = exportSubtitle,
                            )
                        ) {
                            Biometrics.Outcome.Succeeded ->
                                model.exportBackup(exportPassword)?.let { bytes ->
                                    pending = bytes
                                    model.openingFilePicker()
                                    save.launch("mfa-backup.mfabackup")
                                }
                            Biometrics.Outcome.Cancelled -> Unit
                            is Biometrics.Outcome.Failed -> problem = outcome.message
                        }
                        isWorking = false
                    }
                },
            ) { Text(stringResource(R.string.backup_export_action)) }

            HorizontalDivider()

            Text(stringResource(R.string.backup_import), style = MaterialTheme.typography.titleMedium)
            Button(onClick = { model.openingFilePicker(); open.launch(arrayOf("*/*")) }) {
                Text(stringResource(if (picked == null) R.string.backup_choose_file else R.string.backup_choose_other))
            }
            if (picked != null) {
                OutlinedTextField(importPassword, { importPassword = it },
                                  label = { Text(stringResource(R.string.backup_password)) },
                                  visualTransformation = PasswordVisualTransformation(),
                                  modifier = Modifier.fillMaxWidth())
                Button(
                    enabled = importPassword.isNotEmpty() && !isWorking,
                    onClick = {
                        picked?.let {
                            isWorking = true
                            model.importBackup(it, importPassword) { scope.launch { onBack() } }
                        }
                    },
                ) { Text(stringResource(R.string.common_import)) }
            }
            Text(
                stringResource(R.string.backup_import_note),
                style = MaterialTheme.typography.bodySmall,
            )
        }
    }
}

/**
 * Shows an account as a QR code, for moving it to another authenticator.
 *
 * **This puts the secret on screen**, so it is behind a deliberate tap and it
 * says so.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ShowQrScreen(
    model: AppViewModel,
    activity: FragmentActivity,
    id: String,
    onBack: () -> Unit,
) {
    var bitmap by remember { mutableStateOf<Bitmap?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    val authTitle = stringResource(R.string.qr_auth_title)
    val authSubtitle = stringResource(R.string.qr_auth_subtitle)

    Scaffold(topBar = { TopAppBar(title = { Text(stringResource(R.string.qr_title)) }, navigationIcon = { BackButton(onBack) }) }) { padding ->
        Column(
            modifier = Modifier.fillMaxSize().padding(padding).padding(24.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
            horizontalAlignment = androidx.compose.ui.Alignment.CenterHorizontally,
        ) {
            bitmap?.let { image ->
                Image(
                    bitmap = image.asImageBitmap(),
                    contentDescription = stringResource(R.string.cd_qr_code),
                    modifier = Modifier.fillMaxWidth().aspectRatio(1f),
                    // Nearest-neighbour: a blurred QR code is an unreadable one.
                    filterQuality = androidx.compose.ui.graphics.FilterQuality.None,
                )
            }

            Text(
                stringResource(R.string.qr_warning),
                style = MaterialTheme.typography.bodySmall,
            )

            problem?.let {
                Text(
                    it,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.error,
                )
            }

            // The deliberate tap is not enough on its own: the app may have
            // been unlocked minutes ago, or left unlocked on a desk. This is
            // the one action that puts a secret where a camera can read it,
            // so it asks again (spec §4, question 10).
            Button(onClick = {
                if (bitmap != null) {
                    bitmap = null
                    return@Button
                }
                scope.launch {
                    problem = null
                    when (
                        val outcome = Biometrics.authorize(
                            activity,
                            title = authTitle,
                            subtitle = authSubtitle,
                        )
                    ) {
                        Biometrics.Outcome.Succeeded ->
                            bitmap = model.exportUri(id)?.let(::encodeQr)
                        Biometrics.Outcome.Cancelled -> Unit
                        is Biometrics.Outcome.Failed -> problem = outcome.message
                    }
                }
            }) {
                Text(stringResource(if (bitmap == null) R.string.qr_show else R.string.qr_hide))
            }
        }
    }
}

/** Renders a payload as a QR bitmap, with ZXing. */
private fun encodeQr(payload: String): Bitmap {
    val size = 512
    val matrix = QRCodeWriter().encode(
        payload,
        BarcodeFormat.QR_CODE,
        size,
        size,
        mapOf(
            // Medium: enough redundancy for a camera to read off a screen
            // without making the modules too small to resolve.
            EncodeHintType.ERROR_CORRECTION to ErrorCorrectionLevel.M,
            EncodeHintType.MARGIN to 1,
        ),
    )

    return Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888).apply {
        for (x in 0 until size) {
            for (y in 0 until size) {
                setPixel(x, y, if (matrix[x, y]) 0xFF000000.toInt() else 0xFFFFFFFF.toInt())
            }
        }
    }
}

private enum class AppLanguage(val tag: String) { SYSTEM(""), ENGLISH("en"), CHINESE("zh-Hant-TW") }

private fun currentLanguage(): AppLanguage {
    val locales = AppCompatDelegate.getApplicationLocales()
    if (locales.isEmpty) return AppLanguage.SYSTEM
    return if (locales[0]?.language == "zh") AppLanguage.CHINESE else AppLanguage.ENGLISH
}

@Composable
private fun AppLanguage.label(): String = when (this) {
    AppLanguage.SYSTEM -> stringResource(R.string.language_system)
    AppLanguage.ENGLISH -> stringResource(R.string.lang_english)
    AppLanguage.CHINESE -> stringResource(R.string.lang_chinese)
}

@Composable
private fun LanguageRow() {
    var isChoosing by remember { mutableStateOf(false) }
    val selected = currentLanguage()

    ListItem(
        headlineContent = { Text(stringResource(R.string.language_title)) },
        supportingContent = { Text(selected.label()) },
        modifier = Modifier.clickableRow { isChoosing = true },
    )

    if (isChoosing) {
        AlertDialog(
            onDismissRequest = { isChoosing = false },
            title = { Text(stringResource(R.string.language_title)) },
            text = {
                Column(modifier = Modifier.selectableGroup()) {
                    AppLanguage.entries.forEach { option ->
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            modifier = Modifier
                                .fillMaxWidth()
                                .heightIn(min = 48.dp)
                                .selectable(
                                    selected = option == selected,
                                    role = Role.RadioButton,
                                    onClick = {
                                        isChoosing = false
                                        AppCompatDelegate.setApplicationLocales(
                                            LocaleListCompat.forLanguageTags(option.tag),
                                        )
                                    },
                                ),
                        ) {
                            RadioButton(selected = option == selected, onClick = null)
                            Text(option.label(), modifier = Modifier.padding(start = 16.dp))
                        }
                    }
                }
            },
            confirmButton = {
                TextButton(onClick = { isChoosing = false }) {
                    Text(stringResource(R.string.common_cancel))
                }
            },
        )
    }
}
