package com.zeyanlin.mfa.ui

import android.app.Application
import android.net.Uri
import android.os.SystemClock
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import com.zeyanlin.mfa.R
import com.zeyanlin.mfa.core.AccountDraft
import com.zeyanlin.mfa.core.AccountView
import com.zeyanlin.mfa.core.ErrorKind
import com.zeyanlin.mfa.core.GroupSortMode
import com.zeyanlin.mfa.core.GroupView
import com.zeyanlin.mfa.core.LockConfig
import com.zeyanlin.mfa.core.MergeSummary
import com.zeyanlin.mfa.core.MfaException
import com.zeyanlin.mfa.core.PasskeyView
import com.zeyanlin.mfa.core.Preferences
import com.zeyanlin.mfa.core.SortMode
import com.zeyanlin.mfa.core.SyncSetKeys
import com.zeyanlin.mfa.core.SyncTargetView
import com.zeyanlin.mfa.core.UriPreview
import com.zeyanlin.mfa.core.VaultHandle
import com.zeyanlin.mfa.core.generateCredentialKey
import com.zeyanlin.mfa.core.generateDataKey
import com.zeyanlin.mfa.core.migrationProgress
import com.zeyanlin.mfa.core.newSetKeys
import com.zeyanlin.mfa.core.previewUri
import com.zeyanlin.mfa.core.unwrapSetKeys
import com.zeyanlin.mfa.core.wrapSetKeys
import com.zeyanlin.mfa.platform.ClipboardCopier
import com.zeyanlin.mfa.platform.CollapsedGroups
import com.zeyanlin.mfa.platform.FolderChoices
import com.zeyanlin.mfa.platform.KeystoreSecrets
import com.zeyanlin.mfa.platform.LockPreferences
import com.zeyanlin.mfa.platform.VaultStore
import com.zeyanlin.mfa.sync.SyncCoordinator
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * The one piece of state the whole app reads.
 *
 * It owns the open vault, and nothing else holds a [VaultHandle], so there is a
 * single place where "change something, then seal and write" happens. Every
 * mutation goes through [mutate], which means a change can never be left
 * unsaved by a code path that forgot.
 */
class AppViewModel(application: Application) : AndroidViewModel(application) {

    enum class Phase { LOADING, NEEDS_SETUP, LOCKED, UNLOCKED }

    data class Message(val title: UiText, val body: UiText)

    /** An `otpauth://` link another app opened, until the user answers. */
    data class Link(val uri: String, val preview: UriPreview)

    /** What happened to a group name, for a dialog that has to answer inline. */
    enum class NameResult { SAVED, TAKEN, FAILED }

    data class UiState(
        val phase: Phase = Phase.LOADING,
        val accounts: List<AccountView> = emptyList(),
        val groups: List<GroupView> = emptyList(),
        /** How the ungrouped accounts are ordered; each group carries its own. */
        val sort: SortMode = SortMode.MANUAL,
        val groupSort: GroupSortMode = GroupSortMode.MANUAL,
        val collapsed: Set<String> = emptySet(),
        val query: String = "",
        val status: UiText? = null,
        val message: Message? = null,
        val link: Link? = null,
        val isSyncing: Boolean = false,
        val hasSyncKey: Boolean = false,
    )

    private val secrets = KeystoreSecrets(application)
    private val store = VaultStore(application)
    private val lockPreferences = LockPreferences(application)
    private val folders = FolderChoices(application)
    private val collapsedGroups = CollapsedGroups(application)
    private val clipboard = ClipboardCopier(application, viewModelScope)

    private val _state = MutableStateFlow(UiState())
    val state: StateFlow<UiState> = _state.asStateFlow()

    private var vault: VaultHandle? = null
    private var ticker: Job? = null
    private var statusReset: Job? = null
    private var leftForeground: Long? = null
    private var isPickingFile = false

    val isLockEnabled: Boolean get() = lockPreferences.isLockEnabled

    // --- lifecycle -------------------------------------------------------

    /** Works out whether this is a first run, and whether to lock. */
    fun start() {
        if (!store.exists) {
            _state.update { it.copy(phase = Phase.NEEDS_SETUP) }
            return
        }
        if (lockPreferences.isLockEnabled) {
            _state.update { it.copy(phase = Phase.LOCKED, hasSyncKey = secrets.syncKey() != null) }
        } else {
            openVault()
        }
    }

    /** First run: make a key, store it, and write an empty vault. */
    fun createVault() = report(uiText(R.string.vm_create_failed)) {
        val key = generateDataKey()
        // Store the key before sealing anything with it: the other order
        // leaves a vault file nothing can read.
        secrets.putDataKey(key)

        val opened = VaultHandle.create(key)
        store.write(opened.seal())
        adopt(opened)
    }

    /** Called once the biometric prompt has succeeded. */
    fun onUnlocked() = openVault()

    fun lock() {
        ticker?.cancel()
        ticker = null
        vault = null
        _state.update {
            it.copy(phase = Phase.LOCKED, accounts = emptyList(), groups = emptyList(), query = "")
        }
    }

    /** Call right before opening the system's file picker, which covers the app. */
    fun openingFilePicker() {
        isPickingFile = true
    }

    fun enteredBackground() {
        leftForeground = SystemClock.elapsedRealtime()
    }

    /** Re-locks if the app was away longer than the user asked for. */
    fun enteredForeground() {
        val left = leftForeground ?: return
        val wasPickingFile = isPickingFile
        leftForeground = null
        isPickingFile = false
        if (_state.value.phase != Phase.UNLOCKED || !lockPreferences.isLockEnabled) return

        val away = (SystemClock.elapsedRealtime() - left) / 1_000
        if (away >= lockAfterSeconds(lockPreferences.backgroundTimeoutSeconds, wasPickingFile)) lock()
    }

    private fun openVault() = report(uiText(R.string.vm_open_failed)) {
        val key = secrets.dataKey()
        if (key == null) {
            // The file is here but the key is gone: a restore onto another
            // device, or the Keystore was cleared. The ciphertext is useless
            // now, and saying so is better than an unexplained failure.
            _state.update {
                it.copy(
                    phase = Phase.NEEDS_SETUP,
                    message = Message(
                        uiText(R.string.vm_unopenable_title),
                        uiText(R.string.vm_unopenable_body),
                    ),
                )
            }
            return@report
        }
        val file = store.read()
        if (file == null) {
            _state.update { it.copy(phase = Phase.NEEDS_SETUP) }
            return@report
        }
        adopt(VaultHandle.open(key, file))
    }

    private fun adopt(opened: VaultHandle) {
        vault = opened
        ensureCredentialKey()
        lockPreferences.mirror(opened.lockConfig())
        _state.update {
            it.copy(phase = Phase.UNLOCKED, hasSyncKey = secrets.syncKey() != null)
        }
        refresh()
        startTicking()
    }

    /**
     * Recomputes the list once a second, so the codes and the countdown rings
     * stay right without every row owning a timer.
     */
    private fun startTicking() {
        ticker?.cancel()
        ticker = viewModelScope.launch {
            while (true) {
                delay(1_000)
                refresh()
            }
        }
    }

    fun pauseTicking() {
        ticker?.cancel()
        ticker = null
    }

    fun resumeTicking() {
        if (_state.value.phase != Phase.UNLOCKED) return
        refresh()
        startTicking()
    }

    private fun refresh() {
        val vault = vault ?: return
        val now = System.currentTimeMillis() / 1_000
        val query = _state.value.query.trim()
        val accounts = runCatching {
            if (query.isEmpty()) vault.accounts(now.toULong())
            else vault.search(query, now.toULong())
        }.getOrElse { emptyList() }
        val groups = runCatching { vault.groups() }.getOrElse { emptyList() }
        val preferences = runCatching { vault.preferences() }.getOrNull()
        _state.update {
            it.copy(
                accounts = accounts,
                groups = groups,
                sort = preferences?.sort ?: it.sort,
                groupSort = preferences?.groupSort ?: it.groupSort,
                collapsed = collapsedGroups.read(),
            )
        }
    }

    fun onQueryChange(query: String) {
        _state.update { it.copy(query = query) }
        refresh()
    }

    // --- mutations -------------------------------------------------------

    /**
     * Runs a change and saves, or reports why it could not.
     *
     * Everything that writes goes through here: that is what guarantees a
     * change is never left only in memory.
     */
    private fun mutate(title: UiText, change: (VaultHandle) -> Unit) {
        val vault = vault ?: return
        report(title) {
            change(vault)
            store.write(vault.seal())
            lockPreferences.mirror(vault.lockConfig())
            refresh()
        }
    }

    private fun nowMs() = System.currentTimeMillis()

    fun openLink(uri: String) = report(uiText(R.string.vm_add_failed)) {
        val link = Link(uri, previewUri(uri))
        _state.update { it.copy(link = link) }
    }

    fun dismissLink() = _state.update { it.copy(link = null) }

    /** Adds a scanned, pasted or confirmed URI. Returns whether it was new. */
    fun add(uri: String, groupId: String? = null): Boolean {
        val vault = vault ?: return false
        val existing = runCatching { vault.duplicateOfUri(uri) }.getOrNull()
        var ok = false
        mutate(uiText(R.string.vm_add_failed)) {
            it.addUri(uri, groupId, nowMs())
            ok = true
        }
        if (ok) show(uiText(if (existing != null) R.string.vm_already_had else R.string.vm_added))
        return ok && existing == null
    }

    fun add(draft: AccountDraft, groupId: String?) {
        mutate(uiText(R.string.vm_add_failed)) { it.addManual(draft, groupId, nowMs()) }
        show(uiText(R.string.vm_added))
    }

    fun delete(id: String) = mutate(uiText(R.string.vm_delete_failed)) { it.delete(id, nowMs()) }

    fun setNote(id: String, note: String?) =
        mutate(uiText(R.string.vm_note_failed)) { it.setNote(id, note, nowMs()) }

    fun rename(id: String, issuer: String?, account: String) =
        mutate(uiText(R.string.vm_rename_failed)) { it.rename(id, issuer, account, nowMs()) }

    fun setTotp(id: String, algorithm: String, digits: Int, period: Int) =
        mutate(uiText(R.string.vm_totp_failed)) {
            it.setTotp(id, algorithm, digits.toUByte(), period.toUInt(), nowMs())
        }

    /** Reorders one section; `ids` are that section's accounts and nothing else. */
    fun reorder(groupId: String?, ids: List<String>) =
        mutate(uiText(R.string.vm_reorder_failed)) { it.reorder(groupId, ids, nowMs()) }

    fun moveToGroup(id: String, groupId: String?) =
        mutate(uiText(R.string.vm_group_failed)) { it.moveToGroup(id, groupId, nowMs()) }

    // --- groups ----------------------------------------------------------

    fun toggleCollapsed(groupId: String) {
        val next = _state.value.collapsed.let { if (groupId in it) it - groupId else it + groupId }
        collapsedGroups.write(next)
        _state.update { it.copy(collapsed = next) }
    }

    /** Creates a group, and moves `moveAccount` into it when given. */
    fun addGroup(name: String, moveAccount: String? = null): NameResult = saveGroup {
        val id = it.addGroup(name, nowMs())
        if (moveAccount != null) it.moveToGroup(moveAccount, id, nowMs())
    }

    fun renameGroup(id: String, name: String): NameResult =
        saveGroup { it.renameGroup(id, name, nowMs()) }

    fun deleteGroup(id: String) =
        mutate(uiText(R.string.vm_group_failed)) { it.deleteGroup(id, nowMs()) }

    fun setGroupSort(id: String, sort: SortMode) =
        mutate(uiText(R.string.vm_group_failed)) { it.setGroupSort(id, sort, nowMs()) }

    fun reorderGroups(ids: List<String>) =
        mutate(uiText(R.string.vm_reorder_failed)) { it.reorderGroups(ids, nowMs()) }

    fun setGroupSortMode(mode: GroupSortMode) {
        val current = vault?.preferences() ?: return
        setPreferences(current.copy(groupSort = mode))
    }

    /**
     * Like [mutate], but a taken or invalid name comes back to the dialog that
     * asked, which shows it under the field instead of in a separate alert.
     */
    private fun saveGroup(change: (VaultHandle) -> Unit): NameResult {
        val vault = vault ?: return NameResult.FAILED
        val title = uiText(R.string.vm_group_failed)
        return try {
            change(vault)
            store.write(vault.seal())
            refresh()
            NameResult.SAVED
        } catch (error: MfaException.Failed) {
            if (error.kind == ErrorKind.BAD_GROUP_NAME) {
                NameResult.TAKEN
            } else {
                present(title, error)
                NameResult.FAILED
            }
        } catch (error: Exception) {
            _state.update {
                it.copy(message = Message(
                    title,
                    error.message?.let(UiText::Raw) ?: uiText(R.string.common_something_wrong),
                ))
            }
            NameResult.FAILED
        }
    }

    fun copy(account: AccountView) {
        val seconds = vault?.preferences()?.clipboardClearSecs?.toInt() ?: 30
        clipboard.copy(account.code, seconds)
        show(uiText(R.string.vm_copied))
    }

    /**
     * The `otpauth://` URI for a QR code to move the account elsewhere.
     *
     * This contains the secret, which is why it is a separate, deliberate call
     * and not part of the list.
     */
    fun exportUri(id: String): String? {
        val vault = vault ?: return null
        return runCatching { vault.accountUri(id) }.getOrNull()
    }

    // --- settings --------------------------------------------------------

    fun lockConfig(): LockConfig? = vault?.lockConfig()
    fun preferences(): Preferences? = vault?.preferences()
    fun syncTargets(): List<SyncTargetView> = vault?.syncTargets() ?: emptyList()

    // --- passkeys ---------------------------------------------------------

    /**
     * Every stored passkey, grouped by site.
     *
     * Read on demand rather than published: unlike the codes, this does not
     * change once a second, and only the screen the user opened wants it.
     */
    fun passkeys(): List<PasskeyView> = vault?.passkeys() ?: emptyList()

    /**
     * Forgets a passkey.
     *
     * Irreversible in a way deleting an account is not: the site keeps its
     * half of the credential, so there is nothing to restore and no way to
     * sign in with it again from any device.
     */
    fun deletePasskey(id: String) =
        mutate(uiText(R.string.vm_passkey_delete_failed)) { it.deletePasskey(id, nowMs()) }

    fun setLockConfig(config: LockConfig) =
        mutate(uiText(R.string.vm_lock_save_failed)) { it.setLockConfig(config, nowMs()) }

    fun setPreferences(preferences: Preferences) =
        mutate(uiText(R.string.vm_settings_save_failed)) { it.setPreferences(preferences, nowMs()) }

    fun upsertSyncTarget(
        target: SyncTargetView,
        token: String?,
        folderUri: Uri?,
    ) {
        val vault = vault ?: return
        report(uiText(R.string.vm_target_save_failed)) {
            val id = vault.upsertSyncTarget(target, nowMs())
            store.write(vault.seal())
            if (!token.isNullOrEmpty()) secrets.putToken(id, token)
            if (folderUri != null) folders.remember(id, folderUri)
            refresh()
        }
    }

    fun removeSyncTarget(id: String) {
        mutate(uiText(R.string.vm_target_remove_failed)) { it.removeSyncTarget(id, nowMs()) }
        secrets.deleteToken(id)
        folders.forget(id)
    }

    // --- backup ----------------------------------------------------------

    suspend fun exportBackup(password: String): ByteArray? {
        val vault = vault ?: return null
        return try {
            withContext(Dispatchers.Default) { vault.exportBackup(password) }
        } catch (error: MfaException.Failed) {
            present(uiText(R.string.vm_export_failed), error)
            null
        }
    }

    fun importBackup(file: ByteArray, password: String, onDone: () -> Unit) {
        val vault = vault ?: return onDone()
        viewModelScope.launch {
            try {
                val summary = withContext(Dispatchers.Default) { vault.importBackup(file, password) }
                // Only write once the import succeeded: the core leaves the vault
                // untouched on a wrong password, and so should the file.
                store.write(vault.seal())
                refresh()
                show(
                    if (summary.added == 0u) uiText(R.string.vm_nothing_new)
                    else UiText.Plural(R.plurals.vm_restored, summary.added.toInt()),
                )
            } catch (error: MfaException.Failed) {
                present(uiText(R.string.vm_import_failed), error)
            }
            onDone()
        }
    }

    // --- migration -------------------------------------------------------

    /** How far through a Google Authenticator export the scanned codes get. */
    fun migrationProgressOf(uris: List<String>) = runCatching { migrationProgress(uris) }

    fun importMigration(uris: List<String>) {
        val vault = vault ?: return
        try {
            val result = vault.importMigration(uris, nowMs())
            store.write(vault.seal())
            refresh()

            if (result.skipped.isEmpty()) {
                show(UiText.Plural(R.plurals.vm_imported, result.summary.added.toInt()))
            } else {
                // Never silent: a user told nothing will assume everything came
                // across and find out when they cannot log in.
                _state.update {
                    it.copy(
                        message = Message(
                            uiText(
                                R.string.vm_imported_skipped,
                                result.summary.added.toInt(),
                                result.skipped.size,
                            ),
                            UiText.Join(
                                result.skipped.map { skipped ->
                                    uiText(R.string.vm_skipped_line, skipped.displayName, skipped.reason)
                                },
                            ),
                        ),
                    )
                }
            }
        } catch (error: MfaException.Failed) {
            present(uiText(R.string.vm_import_failed), error)
        }
    }

    // --- sync ------------------------------------------------------------

    fun syncNow() {
        val vault = vault ?: return
        val key = secrets.syncKey()
        if (key == null) {
            _state.update {
                it.copy(
                    message = Message(
                        uiText(R.string.vm_sync_not_set_up),
                        uiText(R.string.vm_sync_not_set_up_body),
                    ),
                )
            }
            return
        }
        if (_state.value.isSyncing) return

        viewModelScope.launch {
            _state.update { it.copy(isSyncing = true) }
            val result = SyncCoordinator(getApplication(), secrets, vault, key).run()

            try {
                store.write(vault.seal())
            } catch (error: Exception) {
                _state.update {
                    it.copy(
                        isSyncing = false,
                        message = Message(uiText(R.string.vm_synced_save_failed), UiText.Raw(error.message.orEmpty())),
                    )
                }
                return@launch
            }
            refresh()
            _state.update { it.copy(isSyncing = false) }

            if (result.problems.isNotEmpty()) {
                _state.update {
                    it.copy(
                        message = Message(
                            uiText(R.string.vm_sync_problem),
                            UiText.Join(
                                result.problems.map { (label, text) ->
                                    UiText.Format(R.string.vm_problem_line, listOf(UiText.Raw(label), text))
                                },
                            ),
                        ),
                    )
                }
            } else {
                show(summaryLine(result.summary))
            }
        }
    }

    /**
     * Mints this device's credential key if it does not have one.
     *
     * Called whenever a vault is opened, so "the vault is open" implies "the
     * passkey key exists". [com.zeyanlin.mfa.passkey.MfaCredentialProviderService]
     * deliberately does not do this: the provider runs in the same process but
     * can be started without the app, and a key minted on two paths could be
     * minted twice, leaving passkeys that nothing can open.
     */
    private fun ensureCredentialKey() {
        if (secrets.credentialKey() == null) {
            secrets.putCredentialKey(generateCredentialKey())
        }
    }

    /**
     * Starts a new sync set on this device.
     *
     * The set brings its own credential key, so any passkeys already here are
     * resealed under it first. The vault is written before the keystore is
     * touched: if the write fails, nothing has changed and the user can try
     * again. The other order would leave a stored key that does not match the
     * file.
     */
    fun createSyncSet() = report(uiText(R.string.vm_sync_setup_failed)) {
        val vault = vault ?: return@report
        val keys = newSetKeys()
        secrets.credentialKey()?.let { current ->
            vault.adoptCredentialKey(current, keys.credential)
            store.write(vault.seal())
        }
        secrets.putSyncKey(keys.sync)
        secrets.putCredentialKey(keys.credential)
        _state.update { it.copy(hasSyncKey = true) }
        show(uiText(R.string.vm_sync_set_up))
    }

    /** Publishes the wrapped keys so another device can join. */
    fun publishKeyFile(password: String, onDone: (UiText?) -> Unit) {
        val vault = vault ?: return onDone(uiText(R.string.vm_vault_not_open))
        val key = secrets.syncKey() ?: return onDone(uiText(R.string.vm_sync_not_set_up_here))
        val credential =
            secrets.credentialKey() ?: return onDone(uiText(R.string.vm_sync_not_set_up_here))

        viewModelScope.launch {
            try {
                // The credential key travels in the same file as the sync key:
                // a device the user lets read the set's ciphertext is a device
                // they have already decided can sign with their passkeys.
                val wrapped = withContext(Dispatchers.Default) {
                    wrapSetKeys(SyncSetKeys(key, credential), password)
                }
                SyncCoordinator(getApplication(), secrets, vault, key).publishKeyFile(wrapped)
                show(uiText(R.string.vm_key_published))
                onDone(null)
            } catch (error: MfaException.Failed) {
                onDone(UiText.Raw(error.detail))
            } catch (error: Exception) {
                onDone(error.message?.let(UiText::Raw) ?: uiText(R.string.vm_publish_failed))
            }
        }
    }

    /**
     * Joins an existing sync set using the key file on one of the targets.
     *
     * Same ordering as [createSyncSet], for the same reason.
     */
    fun joinSyncSet(password: String, onDone: (UiText?) -> Unit) {
        val vault = vault ?: return onDone(uiText(R.string.vm_vault_not_open))

        viewModelScope.launch {
            try {
                // Any key will do to build the providers; only the targets and
                // their tokens matter for reading the key file.
                val placeholder = secrets.syncKey() ?: ByteArray(32)
                val keyFile = SyncCoordinator(getApplication(), secrets, vault, placeholder)
                    .fetchKeyFile()
                if (keyFile == null) {
                    onDone(uiText(R.string.vm_no_key_file))
                    return@launch
                }
                val keys = withContext(Dispatchers.Default) { unwrapSetKeys(keyFile, password) }
                secrets.credentialKey()?.let { current ->
                    vault.adoptCredentialKey(current, keys.credential)
                    store.write(vault.seal())
                }
                secrets.putSyncKey(keys.sync)
                secrets.putCredentialKey(keys.credential)
                _state.update { it.copy(hasSyncKey = true) }
                show(uiText(R.string.vm_joined))
                onDone(null)
            } catch (error: MfaException.Failed) {
                onDone(UiText.Raw(error.detail))
            } catch (error: Exception) {
                onDone(error.message?.let(UiText::Raw) ?: uiText(R.string.vm_join_failed))
            }
        }
    }

    private fun summaryLine(summary: MergeSummary): UiText {
        if (!summary.changed) return uiText(R.string.vm_up_to_date)
        val parts = buildList {
            if (summary.added > 0u) add(uiText(R.string.vm_summary_added, summary.added.toInt()))
            if (summary.updated > 0u) add(uiText(R.string.vm_summary_updated, summary.updated.toInt()))
            if (summary.deleted > 0u) add(uiText(R.string.vm_summary_removed, summary.deleted.toInt()))
            if (summary.deduped > 0u) {
                add(UiText.Plural(R.plurals.vm_summary_deduped, summary.deduped.toInt()))
            }
            // Counted separately on purpose: the parts above are a sentence
            // about accounts, and a passkey folded into "2 added" would make
            // it false.
            if (summary.passkeysChanged > 0u) {
                add(UiText.Plural(R.plurals.vm_summary_passkeys, summary.passkeysChanged.toInt()))
            }
        }
        return if (parts.isEmpty()) uiText(R.string.vm_synced)
        else UiText.Format(R.string.vm_synced_with, listOf(UiText.Join(parts, R.string.vm_list_separator)))
    }

    // --- reset -----------------------------------------------------------

    /**
     * Deletes everything on this device.
     *
     * Takes the keys out of the Keystore as well as the file: leaving them
     * behind would mean a recovered file could still be read.
     */
    fun resetEverything() {
        lock()
        store.deleteFile()
        secrets.deleteEverything()
        _state.update { it.copy(phase = Phase.NEEDS_SETUP, hasSyncKey = false) }
    }

    // --- reporting -------------------------------------------------------

    fun dismissMessage() = _state.update { it.copy(message = null) }

    private fun show(text: UiText) {
        _state.update { it.copy(status = text) }
        statusReset?.cancel()
        statusReset = viewModelScope.launch {
            delay(3_000)
            _state.update { it.copy(status = null) }
        }
    }

    private fun present(title: UiText, error: MfaException.Failed) {
        _state.update { it.copy(message = Message(title, UiText.Raw(error.detail))) }
    }

    /** Runs a block, turning any failure into something the user can read. */
    private inline fun report(title: UiText, block: () -> Unit) {
        try {
            block()
        } catch (error: MfaException.Failed) {
            present(title, error)
        } catch (error: Exception) {
            _state.update {
                it.copy(message = Message(
                    title,
                    error.message?.let(UiText::Raw) ?: uiText(R.string.common_something_wrong),
                ))
            }
        }
    }
}

/** How long the app may be away; choosing a file gets at least five minutes. */
internal fun lockAfterSeconds(timeoutSeconds: Int, wasPickingFile: Boolean): Int =
    if (wasPickingFile) maxOf(timeoutSeconds, 300) else timeoutSeconds
