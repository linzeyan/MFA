package com.zeyanlin.mfa.ui

import android.content.Context
import androidx.annotation.PluralsRes
import androidx.annotation.StringRes
import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalContext

sealed interface UiText {
    fun get(context: Context): String

    data class Res(@StringRes val id: Int, val args: List<Any> = emptyList()) : UiText {
        override fun get(context: Context): String = context.getString(id, *args.toTypedArray())
    }

    data class Plural(@PluralsRes val id: Int, val count: Int) : UiText {
        override fun get(context: Context): String =
            context.resources.getQuantityString(id, count, count)
    }

    data class Raw(val text: String) : UiText {
        override fun get(context: Context): String = text
    }

    data class Join(val parts: List<UiText>, @StringRes val separator: Int? = null) : UiText {
        override fun get(context: Context): String =
            parts.joinToString(separator?.let(context::getString) ?: "\n") { it.get(context) }
    }

    data class Format(@StringRes val id: Int, val args: List<UiText>) : UiText {
        override fun get(context: Context): String =
            context.getString(id, *args.map { it.get(context) }.toTypedArray())
    }
}

fun uiText(@StringRes id: Int, vararg args: Any): UiText = UiText.Res(id, args.toList())

@Composable
fun UiText.asString(): String = get(LocalContext.current)
