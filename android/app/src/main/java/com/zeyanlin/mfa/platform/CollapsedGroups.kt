package com.zeyanlin.mfa.platform

import android.content.Context

/**
 * Which groups are folded away, on this device only.
 *
 * Kept outside the vault on purpose: whether a section is open is a habit of
 * the screen in your hand, not a fact about your accounts, and syncing it would
 * fold a group on a tablet because you tidied your phone. An id whose group no
 * longer exists is harmless and is simply never looked up.
 */
class CollapsedGroups(context: Context) {

    private val preferences =
        context.getSharedPreferences("mfa-groups", Context.MODE_PRIVATE)

    fun read(): Set<String> = preferences.getStringSet(KEY, emptySet()).orEmpty().toSet()

    fun write(ids: Set<String>) {
        preferences.edit().putStringSet(KEY, ids).apply()
    }

    private companion object {
        const val KEY = "collapsed-group-ids"
    }
}
