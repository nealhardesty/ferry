package com.roadwaffle.ferry.runtime

import android.app.UiModeManager
import android.content.Context
import android.os.Build
import java.util.Locale

/**
 * What this device is called in the names of conflict copies until the person says otherwise (SPEC §18): its model,
 * with its maker when the model does not say it. Not the name somebody gave the phone: that is often their own, and
 * it would go into files and commits that others see.
 */
internal fun modelName(
    maker: String = Build.MANUFACTURER,
    model: String = Build.MODEL,
): String {
    val known = maker.trim().takeUnless { it.isEmpty() || it.equals(Build.UNKNOWN, ignoreCase = true) }
    return when {
        known == null || model.startsWith(known, ignoreCase = true) -> model.trim()
        else -> "${known.replaceFirstChar { it.titlecase(Locale.ROOT) }} ${model.trim()}"
    }
}

/**
 * Light, dark, or as the phone is. Android is told, and keeps it: then the picture at the start, the system's own
 * windows over Ferry and the keyboard are like the rest, before Ferry has read a setting.
 */
internal fun Context.wear(theme: String) =
    getSystemService(UiModeManager::class.java).setApplicationNightMode(nightMode(theme))

internal fun nightMode(theme: String): Int =
    when (theme) {
        "light" -> UiModeManager.MODE_NIGHT_NO
        "dark" -> UiModeManager.MODE_NIGHT_YES
        else -> UiModeManager.MODE_NIGHT_AUTO // as the phone is, for one app
    }
