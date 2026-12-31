package com.zeyanlin.mfa.ui

import android.Manifest
import android.content.pm.PackageManager
import android.util.Size
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import com.zeyanlin.mfa.core.AccountDraft
import com.zeyanlin.mfa.core.AccountView
import com.zeyanlin.mfa.core.GroupView
import com.zeyanlin.mfa.core.MigrationProgress
import com.zeyanlin.mfa.core.UriPreview
import com.zeyanlin.mfa.platform.QrAnalyzer
import java.util.concurrent.Executors
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.selected
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.layout.Row
import com.zeyanlin.mfa.R
import androidx.compose.ui.res.stringResource

/** The ways an account can get in (spec §1). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AddAccountScreen(
    model: AppViewModel,
    groups: List<GroupView>,
    groupId: String?,
    onGroup: (String?) -> Unit,
    onBack: () -> Unit,
    onScan: () -> Unit,
    onManual: () -> Unit,
    onMigration: () -> Unit,
) {
    var pasted by remember { mutableStateOf("") }

    Scaffold(topBar = { TopAppBar(title = { Text(stringResource(R.string.add_account)) }, navigationIcon = { BackButton(onBack) }) }) { padding ->
        Column(modifier = Modifier.fillMaxSize().padding(padding)) {
            if (groups.isNotEmpty()) {
                GroupPicker(groups, groupId, onGroup, Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
            }
            ListItem(
                headlineContent = { Text(stringResource(R.string.add_scan_qr)) },
                modifier = Modifier.clickableRow(onScan),
            )
            ListItem(
                headlineContent = { Text(stringResource(R.string.add_enter_key)) },
                modifier = Modifier.clickableRow(onManual),
            )
            ListItem(
                headlineContent = { Text(stringResource(R.string.add_import_google)) },
                supportingContent = {
                    Text(stringResource(R.string.add_authy_note))
                },
                modifier = Modifier.clickableRow(onMigration),
            )

            OutlinedTextField(
                value = pasted,
                onValueChange = { pasted = it },
                label = { Text(stringResource(R.string.add_paste_link)) },
                placeholder = { Text(stringResource(R.string.example_otpauth)) },
                modifier = Modifier.fillMaxWidth().padding(16.dp),
            )
            Button(
                onClick = { if (model.add(pasted.trim(), groupId)) onBack() },
                enabled = pasted.isNotBlank(),
                modifier = Modifier.padding(horizontal = 16.dp),
            ) { Text(stringResource(R.string.add_from_link)) }
        }
    }
}

/** The camera scanner. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ScannerScreen(onBack: () -> Unit, onFound: (String) -> Unit) {
    val context = LocalContext.current
    var hasPermission by remember {
        mutableStateOf(
            ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) ==
                PackageManager.PERMISSION_GRANTED,
        )
    }
    val request = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestPermission(),
    ) { granted -> hasPermission = granted }

    LaunchedEffect(Unit) {
        if (!hasPermission) request.launch(Manifest.permission.CAMERA)
    }

    Scaffold(topBar = { TopAppBar(title = { Text(stringResource(R.string.scan_title)) }, navigationIcon = { BackButton(onBack) }) }) { padding ->
        Column(modifier = Modifier.fillMaxSize().padding(padding)) {
            if (hasPermission) {
                CameraPreview(onFound = onFound, modifier = Modifier.fillMaxSize())
            } else {
                Text(
                    stringResource(R.string.scan_camera_needed),
                    textAlign = TextAlign.Center,
                    modifier = Modifier.padding(32.dp),
                )
            }
        }
    }
}

/**
 * CameraX preview with the QR analyser attached.
 *
 * `STRATEGY_KEEP_ONLY_LATEST` on purpose: a backlog of frames would make the
 * decode lag behind what the user is pointing at.
 */
@Composable
private fun CameraPreview(onFound: (String) -> Unit, modifier: Modifier = Modifier) {
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    val executor = remember { Executors.newSingleThreadExecutor() }
    var lastFound by remember { mutableStateOf<String?>(null) }

    DisposableEffect(Unit) { onDispose { executor.shutdown() } }

    AndroidView(
        modifier = modifier,
        factory = { viewContext ->
            val previewView = PreviewView(viewContext)
            val providerFuture = ProcessCameraProvider.getInstance(viewContext)

            providerFuture.addListener({
                val provider = providerFuture.get()

                val preview = Preview.Builder().build().also {
                    it.surfaceProvider = previewView.surfaceProvider
                }
                val analysis = ImageAnalysis.Builder()
                    .setTargetResolution(Size(1280, 720))
                    .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                    .build()
                    .also { it.setAnalyzer(executor, QrAnalyzer { payload ->
                        // The camera reports the same code many times a
                        // second; act on it once.
                        if (payload != lastFound) {
                            lastFound = payload
                            onFound(payload)
                        }
                    }) }

                provider.unbindAll()
                provider.bindToLifecycle(
                    lifecycleOwner,
                    CameraSelector.DEFAULT_BACK_CAMERA,
                    preview,
                    analysis,
                )
            }, ContextCompat.getMainExecutor(viewContext))

            previewView
        },
    )
}

/** Typing a key in by hand, for sites that print the secret. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ManualEntryScreen(
    model: AppViewModel,
    groups: List<GroupView>,
    groupId: String?,
    onGroup: (String?) -> Unit,
    onAdded: () -> Unit,
) {
    var issuer by remember { mutableStateOf("") }
    var account by remember { mutableStateOf("") }
    var secret by remember { mutableStateOf("") }
    var algorithm by remember { mutableStateOf("SHA1") }
    var digits by remember { mutableStateOf(6) }
    var period by remember { mutableStateOf(30) }

    Scaffold(topBar = { TopAppBar(title = { Text(stringResource(R.string.manual_title)) }, navigationIcon = { BackButton(onAdded) }) }) { padding ->
        Column(
            modifier = Modifier.fillMaxSize().padding(padding).padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            if (groups.isNotEmpty()) GroupPicker(groups, groupId, onGroup)
            OutlinedTextField(issuer, { issuer = it }, label = { Text(stringResource(R.string.field_service)) },
                              placeholder = { Text(stringResource(R.string.example_service)) },
                              modifier = Modifier.fillMaxWidth())
            OutlinedTextField(account, { account = it }, label = { Text(stringResource(R.string.field_account)) },
                              placeholder = { Text(stringResource(R.string.example_account)) },
                              modifier = Modifier.fillMaxWidth())
            OutlinedTextField(secret, { secret = it }, label = { Text(stringResource(R.string.field_setup_key)) },
                              placeholder = { Text(stringResource(R.string.example_secret)) },
                              supportingText = { Text(stringResource(R.string.manual_key_hint)) },
                              modifier = Modifier.fillMaxWidth())

            Text(stringResource(R.string.manual_advanced), style = MaterialTheme.typography.labelLarge)
            Text(
                stringResource(R.string.manual_advanced_hint),
                style = MaterialTheme.typography.bodySmall,
            )
            TotpChoices(
                algorithm = algorithm, onAlgorithm = { algorithm = it },
                digits = digits, onDigits = { digits = it },
                period = period, onPeriod = { period = it },
                periods = listOf(30, 60),
            )

            Button(
                onClick = {
                    model.add(
                        AccountDraft(
                            issuer = issuer.ifBlank { null },
                            account = account,
                            secret = secret,
                            algorithm = algorithm,
                            digits = digits.toUByte(),
                            period = period.toUInt(),
                        ),
                        groupId,
                    )
                    onAdded()
                },
                enabled = secret.isNotBlank() && (issuer.isNotBlank() || account.isNotBlank()),
            ) { Text(stringResource(R.string.common_add)) }
        }
    }
}

/** Algorithm, digits and period pickers, shared by manual entry and the edit dialog. */
@Composable
internal fun TotpChoices(
    algorithm: String,
    onAlgorithm: (String) -> Unit,
    digits: Int,
    onDigits: (Int) -> Unit,
    period: Int,
    onPeriod: (Int) -> Unit,
    periods: List<Int>,
) {
    Choice(stringResource(R.string.totp_algorithm), listOf("SHA1", "SHA256", "SHA512"), algorithm, onAlgorithm)
    Choice(stringResource(R.string.totp_digits), listOf(6, 7, 8), digits, onDigits)
    Choice(
        stringResource(R.string.totp_period), periods, period, onPeriod,
        format = { stringResource(R.string.totp_period_option, it) },
    )
}

/** A row of options, which is less machinery than a dropdown for three items. */
@Composable
private fun <T> Choice(
    label: String,
    options: List<T>,
    selected: T,
    onSelect: (T) -> Unit,
    format: @Composable (T) -> String = { it.toString() },
) {
    Column {
        Text(label, style = MaterialTheme.typography.bodySmall)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            options.forEach { option ->
                val isSelected = option == selected
                TextButton(
                    onClick = { onSelect(option) },
                    modifier = Modifier.semantics { this.selected = isSelected },
                ) {
                    Text(
                        format(option),
                        fontWeight = if (isSelected) FontWeight.SemiBold else FontWeight.Normal,
                        color = if (isSelected) MaterialTheme.colorScheme.primary
                                else MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
    }
}

/**
 * Importing a Google Authenticator export.
 *
 * A large export is split over several QR codes, and the whole set has to be
 * scanned before anything is imported — a partial import that looks finished
 * is the failure worth designing against here.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun MigrationImportScreen(model: AppViewModel, onFinished: () -> Unit) {
    var scanned by remember { mutableStateOf(listOf<String>()) }
    var progress by remember { mutableStateOf<MigrationProgress?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }

    val notAnExport = stringResource(R.string.migration_not_export)

    fun add(uri: String) {
        if (!uri.lowercase().startsWith("otpauth-migration://")) {
            problem = notAnExport
            return
        }
        if (uri in scanned) return

        val candidate = scanned + uri
        // Ask the core: it rejects codes from a different export, which would
        // otherwise silently lose accounts.
        model.migrationProgressOf(candidate)
            .onSuccess {
                progress = it
                scanned = candidate
                problem = null
            }
            .onFailure { problem = it.message }
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(stringResource(R.string.migration_title)) },
                navigationIcon = { BackButton(onFinished) },
            )
        },
    ) { padding ->
        Column(
            modifier = Modifier.fillMaxSize().padding(padding),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            CameraPreview(onFound = ::add, modifier = Modifier.fillMaxWidth().height(360.dp))

            Column(modifier = Modifier.padding(horizontal = 16.dp)) {
                val current = progress
                if (current == null) {
                    Text(stringResource(R.string.migration_howto))
                } else {
                    Text(
                        stringResource(R.string.migration_scanned, current.scanned.toInt(), current.expected.toInt()),
                        style = MaterialTheme.typography.titleMedium,
                    )
                    if (!current.complete) {
                        val next = current.missing.firstOrNull()?.plus(1)
                        Text(
                            next?.let { stringResource(R.string.migration_scan_next, it.toInt()) }
                                ?: stringResource(R.string.migration_keep_scanning),
                        )
                    }
                }
                problem?.let {
                    Text(it, color = MaterialTheme.colorScheme.error,
                         style = MaterialTheme.typography.bodySmall)
                }

                Button(
                    onClick = {
                        model.importMigration(scanned)
                        onFinished()
                    },
                    enabled = progress?.complete == true,
                    modifier = Modifier.padding(top = 12.dp),
                ) { Text(stringResource(R.string.common_import)) }
            }
        }
    }
}

/** Asks before a link from another app adds an account. */
@Composable
fun AddLinkDialog(preview: UriPreview, onDismiss: () -> Unit, onAdd: () -> Unit) {
    androidx.compose.material3.AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.link_title)) },
        text = {
            Column(
                modifier = Modifier.verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(16.dp),
            ) {
                Text(stringResource(R.string.link_body))
                LinkField(stringResource(R.string.field_service), preview.issuer.orEmpty())
                LinkField(stringResource(R.string.field_account), preview.account)
            }
        },
        confirmButton = { TextButton(onClick = onAdd) { Text(stringResource(R.string.common_add)) } },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.common_cancel)) } },
    )
}

@Composable
private fun LinkField(label: String, value: String) {
    if (value.isBlank()) return
    Column(modifier = Modifier.semantics(mergeDescendants = true) {}) {
        Text(label, style = MaterialTheme.typography.bodySmall)
        Text(
            value,
            style = MaterialTheme.typography.bodyLarge,
            color = MaterialTheme.colorScheme.onSurface,
        )
    }
}

/**
 * Renaming an account, giving it a note, and correcting its code settings.
 *
 * The secret is deliberately not editable: a typo there turns a working account
 * into one that produces plausible-looking wrong codes, which is far harder to
 * diagnose than a missing account. Re-add it instead.
 */
@Composable
fun EditAccountDialog(
    account: AccountView,
    groups: List<GroupView>,
    onDismiss: () -> Unit,
    onSave: (
        issuer: String?, account: String, note: String?,
        algorithm: String, digits: Int, period: Int, groupId: String?,
    ) -> Unit,
) {
    var issuer by remember { mutableStateOf(account.issuer.orEmpty()) }
    var name by remember { mutableStateOf(account.account) }
    var note by remember { mutableStateOf(account.note.orEmpty()) }
    var algorithm by remember { mutableStateOf(account.algorithm) }
    var digits by remember { mutableStateOf(account.digits.toInt()) }
    var period by remember { mutableStateOf(account.period.toInt()) }
    var groupId by remember { mutableStateOf(account.groupId) }
    val periods = remember(account.period) {
        (listOf(30, 60) + account.period.toInt()).distinct().sorted()
    }

    androidx.compose.material3.AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.edit_title)) },
        text = {
            Column(
                modifier = Modifier.verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                if (groups.isNotEmpty()) GroupPicker(groups, groupId, { groupId = it })
                OutlinedTextField(issuer, { issuer = it }, label = { Text(stringResource(R.string.field_service)) })
                OutlinedTextField(name, { name = it }, label = { Text(stringResource(R.string.field_account)) })
                OutlinedTextField(note, { note = it }, label = { Text(stringResource(R.string.field_note)) },
                                  supportingText = { Text(stringResource(R.string.edit_note_hint)) })
                TotpChoices(
                    algorithm = algorithm, onAlgorithm = { algorithm = it },
                    digits = digits, onDigits = { digits = it },
                    period = period, onPeriod = { period = it },
                    periods = periods,
                )
                Text(
                    stringResource(R.string.edit_totp_hint),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        },
        confirmButton = {
            TextButton(onClick = {
                onSave(issuer.ifBlank { null }, name, note.ifBlank { null }, algorithm, digits, period, groupId)
            }) { Text(stringResource(R.string.common_save)) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.common_cancel)) } },
    )
}

@Composable
internal fun BackButton(onBack: () -> Unit) {
    IconButton(onClick = onBack) {
        Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = stringResource(R.string.common_back))
    }
}

internal fun Modifier.clickableRow(onClick: () -> Unit): Modifier =
    this.clickable(onClick = onClick)
