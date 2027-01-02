package com.roadwaffle.ferry.runtime

import java.net.URLDecoder

/**
 * Links into Ferry (SPEC §21.3). A link only navigates: it can come from any page and any app, so nothing here
 * changes a file or a setting. The one that would, `ferry://sync/<id>/run`, opens the sync and asks.
 */
internal object FerryLink {
    private const val SCHEME = "ferry://"

    /** Where a link leads; `null` for one Ferry does not know. `ferry://google-client` has an inbox of its own. */
    fun destination(link: String?): Destination? {
        if (link == null || !link.startsWith(SCHEME, ignoreCase = true)) return null
        val rest = link.substring(SCHEME.length).substringBefore('#')
        val parts = rest.substringBefore('?').split('/').filter { it.isNotEmpty() }
        return when (parts.firstOrNull()?.lowercase()) {
            "syncs" -> Destination.Syncs
            "sync" -> sync(parts.drop(1))
            "open" -> open(rest.substringAfter('?', ""))
            else -> null
        }
    }

    private fun sync(parts: List<String>): Destination? {
        val id = parts.firstOrNull()?.toLongOrNull()?.takeIf { it > 0 } ?: return Destination.Syncs
        return when {
            parts.size == 1 -> Destination.Sync(id)
            parts.size == 2 && parts[1] == "run" -> Destination.AskToRun(id)
            else -> null
        }
    }

    private fun open(query: String): Destination? {
        val values =
            query.split('&').filter { '=' in it }.associate {
                it.substringBefore('=') to (decoded(it.substringAfter('=')) ?: return null)
            }
        val location = values["location"]?.toLongOrNull()?.takeIf { it > 0 } ?: return null
        val steps = values["path"].orEmpty().split('/').filter { it.isNotEmpty() && it != "." }
        // A path that climbs is not a path inside the location.
        if (".." in steps || steps.any { '\u0000' in it }) return null
        return Destination.Folder(location, steps.joinToString("/"))
    }

    /** A plus is a plus: only forms write a space that way, and a name can have one. */
    private fun decoded(text: String): String? =
        try {
            URLDecoder.decode(text.replace("+", "%2B"), "UTF-8")
        } catch (_: IllegalArgumentException) {
            null
        }
}
