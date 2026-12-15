package com.zeyanlin.mfa.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.ArrowDropDown
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.zeyanlin.mfa.R
import com.zeyanlin.mfa.core.GroupSortMode
import com.zeyanlin.mfa.core.GroupView

/** Manage groups: how they are ordered, and create, rename, move and delete them. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun GroupsScreen(
    model: AppViewModel,
    state: AppViewModel.UiState,
    onBack: () -> Unit,
) {
    var isCreating by remember { mutableStateOf(false) }
    var renaming by remember { mutableStateOf<GroupView?>(null) }
    var pendingDeletion by remember { mutableStateOf<GroupView?>(null) }
    val ids = state.groups.map { it.id }
    val isManual = state.groupSort == GroupSortMode.MANUAL

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(stringResource(R.string.groups_title)) },
                navigationIcon = { BackButton(onBack) },
                actions = {
                    IconButton(onClick = { isCreating = true }) {
                        Icon(Icons.Default.Add, contentDescription = stringResource(R.string.group_new))
                    }
                },
            )
        },
    ) { padding ->
        if (state.groups.isEmpty()) {
            Column(
                modifier = Modifier.fillMaxSize().padding(padding).padding(32.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.Center,
            ) {
                Text(stringResource(R.string.groups_empty_title), style = MaterialTheme.typography.titleMedium)
                Text(
                    stringResource(R.string.groups_empty_body),
                    style = MaterialTheme.typography.bodyMedium,
                    textAlign = TextAlign.Center,
                    modifier = Modifier.padding(top = 8.dp),
                )
                TextButton(onClick = { isCreating = true }, modifier = Modifier.padding(top = 16.dp)) {
                    Text(stringResource(R.string.group_new))
                }
            }
        } else {
            LazyColumn(modifier = Modifier.fillMaxSize().padding(padding)) {
                item(key = "order") {
                    Column(modifier = Modifier.padding(16.dp)) {
                        Text(stringResource(R.string.group_order), style = MaterialTheme.typography.labelLarge)
                        SingleChoiceSegmentedButtonRow(
                            modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
                        ) {
                            val choices = listOf(
                                GroupSortMode.MANUAL to R.string.settings_order_manual,
                                GroupSortMode.NAME_ASC to R.string.group_order_name,
                            )
                            choices.forEachIndexed { index, (mode, label) ->
                                SegmentedButton(
                                    selected = state.groupSort == mode,
                                    onClick = { model.setGroupSortMode(mode) },
                                    shape = SegmentedButtonDefaults.itemShape(index, choices.size),
                                ) { Text(stringResource(label), maxLines = 1) }
                            }
                        }
                    }
                    HorizontalDivider()
                }
                items(state.groups, key = { it.id }) { group ->
                    var isMenuOpen by remember { mutableStateOf(false) }
                    ListItem(
                        headlineContent = { Text(group.name, maxLines = 1) },
                        supportingContent = {
                            Text(pluralStringResource(R.plurals.group_account_count, group.count.toInt(), group.count.toInt()))
                        },
                        trailingContent = {
                            Box {
                                IconButton(onClick = { isMenuOpen = true }) {
                                    Icon(Icons.Default.MoreVert, contentDescription = stringResource(R.string.cd_more))
                                }
                                DropdownMenu(expanded = isMenuOpen, onDismissRequest = { isMenuOpen = false }) {
                                    if (isManual) {
                                        MoveItems(
                                            up = movedIds(ids, group.id, -1),
                                            down = movedIds(ids, group.id, 1),
                                            onMove = { isMenuOpen = false; model.reorderGroups(it) },
                                        )
                                    }
                                    DropdownMenuItem(
                                        text = { Text(stringResource(R.string.group_delete_menu)) },
                                        onClick = { isMenuOpen = false; pendingDeletion = group },
                                    )
                                }
                            }
                        },
                        modifier = Modifier.clickable { renaming = group },
                    )
                    HorizontalDivider()
                }
            }
        }
    }

    if (isCreating) {
        GroupNameDialog(
            title = stringResource(R.string.group_new),
            initial = "",
            onDismiss = { isCreating = false },
            onSave = { model.addGroup(it) },
        )
    }
    renaming?.let { group ->
        GroupNameDialog(
            title = stringResource(R.string.group_rename_title),
            initial = group.name,
            onDismiss = { renaming = null },
            onSave = { name ->
                if (name == group.name) AppViewModel.NameResult.SAVED else model.renameGroup(group.id, name)
            },
        )
    }
    pendingDeletion?.let { group ->
        DeleteGroupDialog(
            group = group,
            onConfirm = { model.deleteGroup(group.id); pendingDeletion = null },
            onDismiss = { pendingDeletion = null },
        )
    }
}

/**
 * "Move up" and "Move down" as menu items. A null order means the group is
 * already at that end, so the item is shown but cannot be chosen.
 */
@Composable
internal fun MoveItems(up: List<String>?, down: List<String>?, onMove: (List<String>) -> Unit) {
    DropdownMenuItem(
        text = { Text(stringResource(R.string.group_move_up)) },
        enabled = up != null,
        onClick = { up?.let(onMove) },
    )
    DropdownMenuItem(
        text = { Text(stringResource(R.string.group_move_down)) },
        enabled = down != null,
        onClick = { down?.let(onMove) },
    )
}

/** A menu item with a check in front of the one that is current. */
@Composable
internal fun CheckedItem(text: String, checked: Boolean, onClick: () -> Unit) {
    DropdownMenuItem(
        text = { Text(text) },
        leadingIcon = {
            if (checked) Icon(Icons.Default.Check, contentDescription = null)
            else Box(Modifier.size(24.dp))
        },
        onClick = onClick,
    )
}

/**
 * Asks for a group's name.
 *
 * A name the core refuses is shown under the field and the dialog stays open,
 * so the user fixes it where they typed it. Save is off while the name is empty.
 */
@Composable
internal fun GroupNameDialog(
    title: String,
    initial: String,
    onDismiss: () -> Unit,
    onSave: (String) -> AppViewModel.NameResult,
) {
    var name by remember { mutableStateOf(initial) }
    var isTaken by remember { mutableStateOf(false) }
    val focus = remember { FocusRequester() }
    val trimmed = name.trim()

    LaunchedEffect(Unit) { focus.requestFocus() }

    fun save() {
        if (trimmed.isEmpty()) return
        when (onSave(trimmed)) {
            AppViewModel.NameResult.TAKEN -> isTaken = true
            else -> onDismiss()
        }
    }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            OutlinedTextField(
                value = name,
                onValueChange = { name = it; isTaken = false },
                label = { Text(stringResource(R.string.group_name)) },
                singleLine = true,
                isError = isTaken,
                supportingText = if (isTaken) {
                    { Text(stringResource(R.string.group_name_taken, trimmed)) }
                } else null,
                keyboardOptions = KeyboardOptions(
                    capitalization = KeyboardCapitalization.Sentences,
                    imeAction = ImeAction.Done,
                ),
                keyboardActions = KeyboardActions(onDone = { save() }),
                modifier = Modifier.fillMaxWidth().focusRequester(focus),
            )
        },
        confirmButton = {
            TextButton(onClick = ::save, enabled = trimmed.isNotEmpty()) {
                Text(stringResource(R.string.common_save))
            }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.common_cancel)) } },
    )
}

@Composable
internal fun DeleteGroupDialog(group: GroupView, onConfirm: () -> Unit, onDismiss: () -> Unit) {
    val count = group.count.toInt()
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.group_delete_title, group.name)) },
        text = {
            Text(
                if (count == 0) stringResource(R.string.group_delete_empty)
                else pluralStringResource(R.plurals.group_delete_body, count, count),
            )
        },
        confirmButton = {
            TextButton(onClick = onConfirm) {
                Text(stringResource(R.string.group_delete_action), color = MaterialTheme.colorScheme.error)
            }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.common_cancel)) } },
    )
}

/** "No group" and every group, as a dropdown that looks like a field. */
@Composable
internal fun GroupPicker(
    groups: List<GroupView>,
    selected: String?,
    onSelect: (String?) -> Unit,
    modifier: Modifier = Modifier,
) {
    var isOpen by remember { mutableStateOf(false) }
    val current = groups.firstOrNull { it.id == selected }?.name ?: stringResource(R.string.group_none)

    Box(modifier) {
        OutlinedTextField(
            value = current,
            onValueChange = {},
            readOnly = true,
            singleLine = true,
            label = { Text(stringResource(R.string.group_field)) },
            trailingIcon = { Icon(Icons.Default.ArrowDropDown, contentDescription = null) },
            modifier = Modifier.fillMaxWidth(),
        )
        // A read-only field swallows taps, so the tap target sits on top.
        Box(
            Modifier.matchParentSize().clickable(role = Role.DropdownList) { isOpen = true },
        )
        DropdownMenu(expanded = isOpen, onDismissRequest = { isOpen = false }) {
            CheckedItem(stringResource(R.string.group_none), selected == null) {
                isOpen = false; onSelect(null)
            }
            groups.forEach { group ->
                CheckedItem(group.name, group.id == selected) {
                    isOpen = false; onSelect(group.id)
                }
            }
        }
    }
}
