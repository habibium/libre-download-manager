package io.github.habibium.libredownloadmanager

import android.app.Activity
import android.content.Context
import android.content.res.Configuration
import java.util.Locale

/** The app speaks only English. Without this, its numbers would have the digits of the language of the system. */
object Language {
    val locale: Locale get() = Locale.getDefault().takeIf { it.language == "en" } ?: Locale.UK

    /** Null if nothing has to change. The layout still goes in the direction of the system. */
    private fun override(context: Context): Configuration? {
        val system = context.resources.configuration.locales[0]
        if (system.language == "en") return null
        return Configuration().apply {
            fontScale = 0f
            setLocale(Language.locale)
            setLayoutDirection(system)
        }
    }

    fun wrap(context: Context): Context = override(context)?.let(context::createConfigurationContext) ?: context

    /** Before the activity has asked for its resources. */
    fun apply(activity: Activity, base: Context) {
        override(base)?.let(activity::applyOverrideConfiguration)
    }
}
