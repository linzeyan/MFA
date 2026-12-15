package com.zeyanlin.mfa.ui

import android.provider.Settings
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.Sync
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FloatingActionButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.SwipeToDismissBox
import androidx.compose.material3.SwipeToDismissBoxValue
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.rememberSwipeToDismissBoxState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.zeyanlin.mfa.R
import com.zeyanlin.mfa.core.AccountView
import com.zeyanlin.mfa.core.GroupSortMode
import com.zeyanlin.mfa.core.GroupView
import com.zeyanlin.mfa.core.SortMode

/** The main screen: every account, its code, and how long that code has left. */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalFoundationApi::class)
@Composable
fun AccountListScreen(
    model: AppViewModel,
    state: AppViewModel.UiState,
    onAdd: () -> Unit,
    onSettings: () -> Unit,
    onGroups: () -> Unit,
    onShowQr: (String) -> Unit,
) {
    var pendingDeletion by remember { mutableStateOf<AccountView?>(null) }
    var editing by remember { mutableStateOf<AccountView?>(null) }
    var moving by remember { mutableStateOf<AccountView?>(null) }
    var creatingGroupFor by remember { mutableStateOf<AccountView?>(null) }
    var renamingGroup by remember { mutableStateOf<GroupView?>(null) }
    var deletingGroup by remember { mutableStateOf<GroupView?>(null) }
    var isOverflowOpen by remember { mutableStateOf(false) }

    val isSearching = state.query.isNotBlank()
    val sections = remember(state.accounts, state.groups, isSearching) {
        splitSections(state.accounts, state.groups, isSearching)
    }
    val groupIds = state.groups.map { it.id }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("MFA") },
                actions = {
                    IconButton(onClick = model::syncNow, enabled = state.hasSyncKey && !state.isSyncing) {
                        Icon(Icons.Default.Sync, contentDescription = stringResource(R.string.cd_sync))
                    }
                    IconButton(onClick = onSettings) {
                        Icon(Icons.Default.Settings, contentDescription = stringResource(R.string.cd_settings))
                    }
                    IconButton(onClick = model::lock) {
                        Icon(Icons.Default.Lock, contentDescription = stringResource(R.string.cd_lock))
                    }
                    Box {
                        IconButton(onClick = { isOverflowOpen = true }) {
                            Icon(Icons.Default.MoreVert, contentDescription = stringResource(R.string.cd_more))
                        }
                        DropdownMenu(expanded = isOverflowOpen, onDismissRequest = { isOverflowOpen = false }) {
                            DropdownMenuItem(
                                text = { Text(stringResource(R.string.groups_title)) },
                                onClick = { isOverflowOpen = false; onGroups() },
                            )
                        }
                    }
                },
            )
        },
        floatingActionButton = {
            FloatingActionButton(onClick = onAdd) {
                Icon(Icons.Default.Add, contentDescription = stringResource(R.string.add_account))
            }
        },
    ) { padding ->
        Column(modifier = Modifier.fillMaxSize().padding(padding)) {
            OutlinedTextField(
                value = state.query,
                onValueChange = model::onQueryChange,
                placeholder = { Text(stringResource(R.string.list_search)) },
                singleLine = true,
                modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
            )

            if (state.accounts.isEmpty() && (isSearching || state.groups.isEmpty())) {
                EmptyState(hasQuery = isSearching, onAdd = onAdd)
            } else {
                LazyColumn(modifier = Modifier.fillMaxSize()) {
                    fun accountRows(section: Section) {
                        val ids = section.accounts.map { it.id }
                        val isManual = !isSearching &&
                            (if (section.group == null) state.sort else section.group.sort) == SortMode.MANUAL
                        items(section.accounts, key = { it.id }) { account ->
                            Column(modifier = Modifier.animateItem()) {
                                SwipeToEdit(onEdit = { editing = account }) {
                                    AccountRow(
                                        account = account,
                                        onCopy = { model.copy(account) },
                                        onEdit = { editing = account },
                                        onShowQr = { onShowQr(account.id) },
                                        onDelete = { pendingDeletion = account },
                                        onMoveToGroup = { moving = account },
                                        canReorder = isManual,
                                        up = movedIds(ids, account.id, -1),
                                        down = movedIds(ids, account.id, 1),
                                        onReorder = { model.reorder(section.group?.id, it) },
                                    )
                                }
                                HorizontalDivider()
                            }
                        }
                    }

                    sections.forEach { section ->
                        val group = section.group
                        if (group == null) {
                            accountRows(section)
                        } else {
                            val isOpen = isSearching || group.id !in state.collapsed
                            item(key = "group:${group.id}") {
                                GroupHeader(
                                    group = group,
                                    count = if (isSearching) section.accounts.size else group.count.toInt(),
                                    isOpen = isOpen,
                                    isSearching = isSearching,
                                    canReorder = state.groupSort == GroupSortMode.MANUAL,
                                    up = movedIds(groupIds, group.id, -1),
                                    down = movedIds(groupIds, group.id, 1),
                                    onToggle = { model.toggleCollapsed(group.id) },
                                    onRename = { renamingGroup = group },
                                    onSort = { model.setGroupSort(group.id, it) },
                                    onReorder = model::reorderGroups,
                                    onDelete = { deletingGroup = group },
                                    modifier = Modifier.animateItem(),
                                )
                            }
                            if (isOpen) {
                                if (section.accounts.isEmpty()) {
                                    item(key = "empty:${group.id}") {
                                        Text(
                                            stringResource(R.string.group_empty_row),
                                            style = MaterialTheme.typography.bodyMedium,
                                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                                            modifier = Modifier.animateItem()
                                                .fillMaxWidth()
                                                .padding(horizontal = 16.dp, vertical = 12.dp),
                                        )
                                    }
                                } else {
                                    accountRows(section)
                                }
                            }
                        }
                    }
                }
            }

            AnimatedVisibility(visible = state.status != null || state.isSyncing) {
                Surface(tonalElevation = 2.dp, modifier = Modifier.fillMaxWidth()) {
                    Row(
                        modifier = Modifier.fillMaxWidth().padding(12.dp),
                        horizontalArrangement = Arrangement.Center,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        if (state.isSyncing) {
                            CircularProgressIndicator(modifier = Modifier.size(14.dp))
                        }
                        Text(
                            state.status?.asString() ?: stringResource(R.string.list_syncing),
                            style = MaterialTheme.typography.bodySmall,
                            modifier = Modifier.padding(start = if (state.isSyncing) 8.dp else 0.dp),
                        )
                    }
                }
            }
        }
    }

    pendingDeletion?.let { account ->
        AlertDialog(
            onDismissRequest = { pendingDeletion = null },
            title = { Text(stringResource(R.string.list_delete_title, account.displayName)) },
            text = {
                Text(stringResource(R.string.list_delete_body))
            },
            confirmButton = {
                TextButton(onClick = {
                    model.delete(account.id)
                    pendingDeletion = null
                }) { Text(stringResource(R.string.common_delete)) }
            },
            dismissButton = {
                TextButton(onClick = { pendingDeletion = null }) { Text(stringResource(R.string.common_cancel)) }
            },
        )
    }

    editing?.let { account ->
        EditAccountDialog(
            account = account,
            groups = state.groups,
            onDismiss = { editing = null },
            onSave = { issuer, name, note, algorithm, digits, period, groupId ->
                model.rename(account.id, issuer, name)
                model.setNote(account.id, note)
                if (groupId != account.groupId) model.moveToGroup(account.id, groupId)
                if (algorithm != account.algorithm || digits != account.digits.toInt() ||
                    period != account.period.toInt()
                ) {
                    model.setTotp(account.id, algorithm, digits, period)
                }
                editing = null
            },
        )
    }

    moving?.let { account ->
        MoveToGroupDialog(
            groups = state.groups,
            current = account.groupId,
            onPick = { groupId ->
                if (groupId != account.groupId) model.moveToGroup(account.id, groupId)
                moving = null
            },
            onNewGroup = { creatingGroupFor = account; moving = null },
            onDismiss = { moving = null },
        )
    }

    creatingGroupFor?.let { account ->
        GroupNameDialog(
            title = stringResource(R.string.group_new),
            initial = "",
            onDismiss = { creatingGroupFor = null },
            onSave = { model.addGroup(it, moveAccount = account.id) },
        )
    }

    renamingGroup?.let { group ->
        GroupNameDialog(
            title = stringResource(R.string.group_rename_title),
            initial = group.name,
            onDismiss = { renamingGroup = null },
            onSave = { name ->
                if (name == group.name) AppViewModel.NameResult.SAVED else model.renameGroup(group.id, name)
            },
        )
    }

    deletingGroup?.let { group ->
        DeleteGroupDialog(
            group = group,
            onConfirm = { model.deleteGroup(group.id); deletingGroup = null },
            onDismiss = { deletingGroup = null },
        )
    }
}

/**
 * A section header: the whole row folds and unfolds it, and a long press opens
 * the group's menu.
 *
 * While searching the header is only a label — every section with a match is
 * open, so there is nothing to toggle, and moving things around under a
 * filtered list would reorder only part of a section.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun GroupHeader(
    group: GroupView,
    count: Int,
    isOpen: Boolean,
    isSearching: Boolean,
    canReorder: Boolean,
    up: List<String>?,
    down: List<String>?,
    onToggle: () -> Unit,
    onRename: () -> Unit,
    onSort: (SortMode) -> Unit,
    onReorder: (List<String>) -> Unit,
    onDelete: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var isMenuOpen by remember { mutableStateOf(false) }

    // Compose scales its own animations by the system setting, but the spec
    // asks for the jump to be certain, so it is decided here as well.
    val context = LocalContext.current
    val isAnimationOff = remember {
        Settings.Global.getFloat(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f
    }
    val rotation by animateFloatAsState(
        targetValue = if (isOpen) 90f else 0f,
        animationSpec = if (isAnimationOff) snap() else tween(200, easing = FastOutSlowInEasing),
        label = "chevron",
    )

    val label = pluralStringResource(R.plurals.group_header_label, count, group.name, count)
    val stateText = stringResource(if (isOpen) R.string.group_expanded else R.string.group_collapsed)
    val toggleLabel = stringResource(if (isOpen) R.string.group_collapse else R.string.group_expand)
    val moreLabel = stringResource(R.string.cd_more)

    Box(modifier) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = 48.dp)
                .then(
                    if (isSearching) Modifier
                    else Modifier.combinedClickable(
                        onClickLabel = toggleLabel,
                        onLongClickLabel = moreLabel,
                        role = Role.Button,
                        onClick = onToggle,
                        onLongClick = { isMenuOpen = true },
                    ),
                )
                .semantics(mergeDescendants = true) {
                    heading()
                    contentDescription = label
                    if (!isSearching) stateDescription = stateText
                }
                .padding(horizontal = 16.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (!isSearching) {
                Icon(
                    Icons.AutoMirrored.Filled.KeyboardArrowRight,
                    contentDescription = null,
                    modifier = Modifier.rotate(rotation),
                )
                Spacer(Modifier.width(8.dp))
            }
            Text(
                group.name,
                style = MaterialTheme.typography.titleSmall,
                fontWeight = FontWeight.SemiBold,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            Text(
                "$count",
                style = MaterialTheme.typography.bodyMedium.copy(fontFeatureSettings = "tnum"),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                modifier = Modifier.padding(start = 12.dp),
            )
        }

        DropdownMenu(expanded = isMenuOpen, onDismissRequest = { isMenuOpen = false }) {
            DropdownMenuItem(
                text = { Text(stringResource(R.string.group_rename)) },
                onClick = { isMenuOpen = false; onRename() },
            )
            Text(
                stringResource(R.string.group_sort_accounts),
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(horizontal = 12.dp, vertical = 8.dp),
            )
            CheckedItem(stringResource(R.string.settings_order_manual), group.sort == SortMode.MANUAL) {
                isMenuOpen = false; onSort(SortMode.MANUAL)
            }
            CheckedItem(stringResource(R.string.settings_order_issuer), group.sort == SortMode.ISSUER_ASC) {
                isMenuOpen = false; onSort(SortMode.ISSUER_ASC)
            }
            if (canReorder) {
                HorizontalDivider()
                MoveItems(up, down) { isMenuOpen = false; onReorder(it) }
            }
            HorizontalDivider()
            DropdownMenuItem(
                text = {
                    Text(
                        stringResource(R.string.group_delete_menu),
                        color = MaterialTheme.colorScheme.error,
                    )
                },
                onClick = { isMenuOpen = false; onDelete() },
            )
        }
    }
}

/** Where to put one account: no group, any group, or a new one. */
@Composable
private fun MoveToGroupDialog(
    groups: List<GroupView>,
    current: String?,
    onPick: (String?) -> Unit,
    onNewGroup: () -> Unit,
    onDismiss: () -> Unit,
) {
    @Composable
    fun Choice(text: String, checked: Boolean, onClick: () -> Unit) {
        ListItem(
            headlineContent = { Text(text, maxLines = 1, overflow = TextOverflow.Ellipsis) },
            leadingContent = {
                if (checked) Icon(Icons.Default.Check, contentDescription = null)
                else Spacer(Modifier.size(24.dp))
            },
            colors = ListItemDefaults.colors(containerColor = Color.Transparent),
            modifier = Modifier.clickable(role = Role.RadioButton, onClick = onClick),
        )
    }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.group_move_to)) },
        text = {
            Column(modifier = Modifier.verticalScroll(rememberScrollState())) {
                Choice(stringResource(R.string.group_none), current == null) { onPick(null) }
                groups.forEach { group ->
                    Choice(group.name, group.id == current) { onPick(group.id) }
                }
                Choice(stringResource(R.string.group_new_menu), false, onNewGroup)
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) { Text(stringResource(R.string.common_cancel)) }
        },
    )
}

@Composable
private fun EmptyState(hasQuery: Boolean, onAdd: () -> Unit) {
    Column(
        modifier = Modifier.fillMaxSize().padding(32.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        Text(
            stringResource(if (hasQuery) R.string.list_empty_no_match else R.string.list_empty_title),
            style = MaterialTheme.typography.titleMedium,
        )
        Text(
            stringResource(if (hasQuery) R.string.list_empty_try_other else R.string.list_empty_body),
            style = MaterialTheme.typography.bodyMedium,
            textAlign = TextAlign.Center,
            modifier = Modifier.padding(top = 8.dp),
        )
        if (!hasQuery) {
            TextButton(onClick = onAdd, modifier = Modifier.padding(top = 16.dp)) {
                Text(stringResource(R.string.add_account))
            }
        }
    }
}

@Composable
private fun SwipeToEdit(onEdit: () -> Unit, content: @Composable () -> Unit) {
    val state = rememberSwipeToDismissBoxState(
        confirmValueChange = { value ->
            if (value == SwipeToDismissBoxValue.StartToEnd) onEdit()
            false
        },
    )
    SwipeToDismissBox(
        state = state,
        enableDismissFromEndToStart = false,
        backgroundContent = {
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .background(MaterialTheme.colorScheme.secondaryContainer)
                    .padding(horizontal = 24.dp),
                contentAlignment = Alignment.CenterStart,
            ) {
                Icon(
                    Icons.Default.Edit,
                    contentDescription = stringResource(R.string.menu_edit),
                    tint = MaterialTheme.colorScheme.onSecondaryContainer,
                )
            }
        },
    ) {
        Surface(color = MaterialTheme.colorScheme.surface) { content() }
    }
}

/** One account. Tapping the row copies, because that is what it is for. */
@Composable
private fun AccountRow(
    account: AccountView,
    onCopy: () -> Unit,
    onEdit: () -> Unit,
    onShowQr: () -> Unit,
    onDelete: () -> Unit,
    onMoveToGroup: () -> Unit,
    canReorder: Boolean,
    up: List<String>?,
    down: List<String>?,
    onReorder: (List<String>) -> Unit,
) {
    var isMenuOpen by remember { mutableStateOf(false) }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onCopy)
            .padding(horizontal = 16.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text(
                account.issuer ?: account.account,
                style = MaterialTheme.typography.titleSmall,
                maxLines = 1,
            )
            if (account.issuer != null && account.account.isNotEmpty()) {
                Text(
                    account.account,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                )
            }
            Text(
                grouped(account.code),
                style = MaterialTheme.typography.headlineSmall.copy(fontFamily = FontFamily.Monospace),
            )
        }

        CountdownRing(
            remaining = account.remainingSecs.toInt(),
            period = account.period.toInt(),
        )

        Box {
            IconButton(onClick = { isMenuOpen = true }) {
                Icon(Icons.Default.MoreVert, contentDescription = stringResource(R.string.cd_more))
            }
            DropdownMenu(expanded = isMenuOpen, onDismissRequest = { isMenuOpen = false }) {
                DropdownMenuItem(text = { Text(stringResource(R.string.menu_copy_code)) },
                                 onClick = { isMenuOpen = false; onCopy() })
                DropdownMenuItem(text = { Text(stringResource(R.string.menu_edit)) },
                                 onClick = { isMenuOpen = false; onEdit() })
                DropdownMenuItem(text = { Text(stringResource(R.string.group_move_to)) },
                                 onClick = { isMenuOpen = false; onMoveToGroup() })
                if (canReorder) MoveItems(up, down) { isMenuOpen = false; onReorder(it) }
                DropdownMenuItem(text = { Text(stringResource(R.string.menu_show_qr)) },
                                 onClick = { isMenuOpen = false; onShowQr() })
                DropdownMenuItem(text = { Text(stringResource(R.string.menu_delete)) },
                                 onClick = { isMenuOpen = false; onDelete() })
            }
        }
    }
}

/**
 * The ring that empties as the code expires.
 *
 * Driven by the seconds the core reports rather than by its own clock, so it
 * cannot drift away from the code it is describing. It goes grey near the
 * end: the useful question is "do I have time to type this?", and a code about
 * to expire is one to wait out rather than one to hurry.
 */
@Composable
private fun CountdownRing(remaining: Int, period: Int) {
    val fraction = if (period > 0) remaining.toFloat() / period else 0f
    val isRunningOut = remaining <= 5
    val colour = if (isRunningOut) MaterialTheme.colorScheme.onSurfaceVariant
                 else MaterialTheme.colorScheme.primary
    val track = MaterialTheme.colorScheme.surfaceVariant

    Box(
        modifier = Modifier.size(34.dp).drawBehind {
            val stroke = 3.dp.toPx()
            val inset = stroke / 2
            val box = Size(size.width - stroke, size.height - stroke)

            drawArc(
                color = track,
                startAngle = 0f, sweepAngle = 360f, useCenter = false,
                topLeft = androidx.compose.ui.geometry.Offset(inset, inset),
                size = box,
                style = Stroke(width = stroke),
            )
            drawArc(
                color = colour,
                startAngle = -90f, sweepAngle = 360f * fraction, useCenter = false,
                topLeft = androidx.compose.ui.geometry.Offset(inset, inset),
                size = box,
                style = Stroke(width = stroke, cap = StrokeCap.Round),
            )
        },
        contentAlignment = Alignment.Center,
    ) {
        Text(
            "$remaining",
            style = MaterialTheme.typography.labelSmall,
            color = if (isRunningOut) MaterialTheme.colorScheme.onSurface else colour,
        )
    }
}

/** `123 456`, which is how people read a code aloud while typing it. */
private fun grouped(code: String): String =
    if (code.length % 2 != 0) code
    else "${code.take(code.length / 2)} ${code.drop(code.length / 2)}"
