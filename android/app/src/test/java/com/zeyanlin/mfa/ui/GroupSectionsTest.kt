package com.zeyanlin.mfa.ui

import com.zeyanlin.mfa.core.AccountView
import com.zeyanlin.mfa.core.GroupView
import com.zeyanlin.mfa.core.SortMode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class GroupSectionsTest {
    private fun account(id: String, group: String?) = AccountView(
        id = id, issuer = id, account = "", displayName = id, code = "000000",
        remainingSecs = 10u, period = 30u, digits = 6u, algorithm = "SHA1",
        note = null, groupId = group,
    )

    private fun group(id: String, count: UInt = 0u) =
        GroupView(id = id, name = id, sort = SortMode.MANUAL, count = count)

    private val work = group("work")
    private val home = group("home")

    @Test
    fun ungrouped_accounts_come_first_and_groups_follow_the_cores_order() {
        val accounts = listOf(account("a", null), account("b", "home"), account("c", "work"), account("d", "home"))

        val sections = splitSections(accounts, listOf(home, work), isSearching = false)

        assertEquals(listOf(null, "home", "work"), sections.map { it.group?.id })
        assertEquals(listOf("b", "d"), sections[1].accounts.map { it.id })
    }

    @Test
    fun an_empty_group_stays_listed_so_it_can_still_be_reached() {
        val sections = splitSections(listOf(account("a", null)), listOf(work), isSearching = false)

        assertEquals(listOf(null, "work"), sections.map { it.group?.id })
        assertEquals(emptyList<AccountView>(), sections[1].accounts)
    }

    @Test
    fun a_search_hides_groups_without_a_match() {
        val sections = splitSections(listOf(account("c", "work")), listOf(home, work), isSearching = true)

        assertEquals(listOf("work"), sections.map { it.group?.id })
    }

    @Test
    fun a_vault_with_no_groups_is_one_headerless_section() {
        val sections = splitSections(listOf(account("a", null), account("b", null)), emptyList(), false)

        assertEquals(1, sections.size)
        assertNull(sections[0].group)
    }

    @Test
    fun an_account_in_an_unknown_group_is_not_lost() {
        val sections = splitSections(listOf(account("a", "gone")), emptyList(), false)

        assertEquals(listOf("a"), sections.single().accounts.map { it.id })
    }

    @Test
    fun moving_up_and_down_swaps_with_the_neighbour() {
        val ids = listOf("a", "b", "c")

        assertEquals(listOf("b", "a", "c"), movedIds(ids, "b", -1))
        assertEquals(listOf("a", "c", "b"), movedIds(ids, "b", 1))
    }

    @Test
    fun the_ends_cannot_move_outwards() {
        val ids = listOf("a", "b", "c")

        assertNull(movedIds(ids, "a", -1))
        assertNull(movedIds(ids, "c", 1))
        assertNull(movedIds(ids, "missing", 1))
    }
}
