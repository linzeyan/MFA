package com.zeyanlin.mfa.ui

import com.zeyanlin.mfa.core.AccountView
import com.zeyanlin.mfa.core.GroupView

/** One run of the list: the ungrouped accounts (`group == null`) or one group. */
data class Section(val group: GroupView?, val accounts: List<AccountView>)

/**
 * Cuts the core's display-ordered list into sections.
 *
 * Never sorts: the core already put every section in the order it should
 * show, so this only has to keep that order. While searching, a group with no
 * match is left out; otherwise every group is kept, empty ones included, so
 * the user can still reach it.
 */
fun splitSections(
    accounts: List<AccountView>,
    groups: List<GroupView>,
    isSearching: Boolean,
): List<Section> {
    val known = groups.mapTo(HashSet()) { it.id }
    // An account naming a group we were not told about is listed as ungrouped
    // rather than hidden: losing sight of a code is worse than misfiling it.
    val ungrouped = accounts.filter { it.groupId == null || it.groupId !in known }
    val byGroup = accounts.filter { it.groupId in known }.groupBy { it.groupId }

    val sections = mutableListOf<Section>()
    if (ungrouped.isNotEmpty()) sections += Section(null, ungrouped)
    for (group in groups) {
        val inGroup = byGroup[group.id].orEmpty()
        if (isSearching && inGroup.isEmpty()) continue
        sections += Section(group, inGroup)
    }
    return sections
}

/**
 * `ids` with `id` moved `offset` places, or null when that would leave the
 * list (or `id` is not in it). Null is what disables "Move up" at the top.
 */
fun movedIds(ids: List<String>, id: String, offset: Int): List<String>? {
    val from = ids.indexOf(id)
    if (from < 0) return null
    val to = from + offset
    if (to !in ids.indices) return null
    return ids.toMutableList().apply { add(to, removeAt(from)) }
}
