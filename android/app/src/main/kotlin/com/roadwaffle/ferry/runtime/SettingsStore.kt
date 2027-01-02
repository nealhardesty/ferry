package com.roadwaffle.ferry.runtime

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.RecentPlace

/** The keys of the settings that Android's screens read (SPEC §18). */
object Keys {
    const val DEVICE_NAME = "general.device_name"
    const val THEME = "appearance.theme"
    const val DEFAULT_VIEW = "appearance.default_view"
    const val ICON_SIZE = "appearance.icon_size"
    const val FOLDERS_FIRST = "appearance.folders_first"
    const val SHOW_HIDDEN = "appearance.show_hidden"
    const val DECORATION = "appearance.embellishments"
    const val LOG_DETAIL = "diagnostics.log_detail"
    const val RECENTS = "recents.enabled"
    const val RECENT_FILES = "recents.files"
    const val RECENT_FOLDERS = "recents.folders"
    const val CONTINUE_READING = "reading.continue"
}

/** Every setting as the core keeps it: its JSON, by its key. Empty until the core has answered. */
data class SettingsState(
    val values: Map<String, String> = emptyMap(),
) {
    val loaded: Boolean get() = values.isNotEmpty()

    fun isOn(key: String): Boolean = values[key] == "true"

    /** What is between the quotes of a setting that is text, and `null` when nothing is chosen. */
    fun text(key: String): String? =
        values[key]?.let { runCatching { Json.parseToJsonElement(it) }.getOrNull() as? JsonPrimitive }?.contentOrNull
}

/** The settings, read once and again when one changes, wherever it was changed. */
class SettingsStore(
    private val core: CoreInterface,
    private val events: Flow<Event>,
    private val scope: CoroutineScope,
) {
    private val mutableState = MutableStateFlow(SettingsState())
    val state: StateFlow<SettingsState> = mutableState.asStateFlow()
    private val reading = Mutex()

    fun begin() {
        scope.launch { events.collect { if (it is Event.SettingChanged || it is Event.Missed) quietly { read() } } }
        scope.launch { quietly { read() } }
    }

    /** One at a time, so that an older answer never comes last. */
    private suspend fun read() =
        reading.withLock {
            mutableState.value = SettingsState(core.settings().associate { it.key to it.valueJson })
        }

    /** Changes a setting. It shows at once, and is as it was when the core refuses, which is thrown. */
    suspend fun set(
        key: String,
        json: String,
    ) {
        val shown = { mutableState.update { SettingsState(it.values + (key to json)) } }
        shown()
        try {
            // Not while they are read: what was read before the change would take its place.
            reading.withLock {
                shown()
                core.setSettingJson(key, json)
            }
        } catch (error: Exception) {
            quietly { read() }
            throw error
        }
    }

    suspend fun setText(
        key: String,
        text: String,
    ) = set(key, JsonPrimitive(text).toString())

    /**
     * What was opened lately, as far as it is asked to be listed: the core stops noting at once when Recents is
     * off, but what it noted before stays, and it cuts the list only when the next file is opened.
     */
    suspend fun recents(
        folders: Boolean?,
        limit: UInt,
    ): List<RecentPlace> {
        if (!state.value.loaded) read()
        val now = state.value
        if (!now.isOn(Keys.RECENTS)) return emptyList()
        val most = { key: String -> now.values[key]?.toIntOrNull() ?: Int.MAX_VALUE }
        val (isFolder, isFile) = core.recents(folders, limit).partition { it.isFolder }
        return (isFolder.take(most(Keys.RECENT_FOLDERS)) + isFile.take(most(Keys.RECENT_FILES)))
            .sortedByDescending { it.openedMs }
    }

    /** Gives a setting that has no default of its own its first value. */
    suspend fun fill(
        key: String,
        text: String,
    ) {
        if (core.settingText(key).isNullOrBlank()) core.setSettingText(key, text)
    }
}
