package com.roadwaffle.ferry.ui.editor

import com.roadwaffle.ferry.runtime.PlacesState
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.Event

/**
 * The texts that are open, each of them once. One with unsaved changes stays when the last screen that showed it
 * has gone, however it went, and is there as it was, with its Undo, when the file is opened again.
 */
internal class OpenTexts(
    private val store: TextStore,
    val drafts: Drafts,
    private val places: StateFlow<PlacesState>,
    /** The main thread's. */
    private val scope: CoroutineScope,
) {
    private data class Key(
        val locationId: Long,
        val path: String,
    )

    private val open = mutableMapOf<Key, OpenText>()

    fun begin(events: Flow<Event>) {
        scope.launch {
            events.collect { event ->
                if (event !is Event.VaultLocked) return@collect
                val vault = places.value.vaults.firstOrNull { it.vault.id == event.vaultId } ?: return@collect
                vault.vault.locationId?.let { lockOut(it) }
            }
        }
        scope.launch {
            // However it was locked: an event can be missed while much happens.
            places.collect { now ->
                now.vaults
                    .filter { !it.unlocked }
                    .mapNotNull { it.vault.locationId }
                    .forEach { lockOut(it) }
            }
        }
        scope.launch { drafts.follow(places) }
    }

    /** The text of a file for one screen, [reader], which gives it back with [leave]. */
    fun take(
        locationId: Long,
        path: String,
        reader: Any,
    ): OpenText {
        val there = open[Key(locationId, path)]
        val text =
            there ?: OpenText(
                locationId,
                path,
                store,
                drafts,
                scope,
                onMoved = { from, to -> moved(locationId, from, to) },
            ).also { open[Key(locationId, path)] = it }
        text.open(reader)
        if (there == null || there.phase is Phase.Failed) text.load() else text.refresh()
        return text
    }

    /** One in a zip is for its own screen alone: nobody can change it. */
    fun inArchive(
        locationId: Long,
        entry: String,
        reader: Any,
        store: TextStore,
    ): OpenText =
        OpenText(locationId, entry, store, drafts, scope).also {
            it.open(reader)
            it.load()
        }

    /** Returns whether it holds unsaved changes that nobody sees any more. */
    fun leave(
        text: OpenText,
        reader: Any,
    ): Boolean {
        text.close(reader)
        if (text.isShown || open[Key(text.locationId, text.path)] !== text) return false
        // One that is just being written is looked at again when it is opened or left the next time.
        if (!text.isDirty && text.saving != Saving.Running) open -= Key(text.locationId, text.path)
        return text.isDirty && text.saving != Saving.Running
    }

    private var hasLooked = false

    /** What was typed last before Ferry was ended. Told once: whoever says Later is not asked again until then. */
    suspend fun leftBehind(): Draft? {
        if (hasLooked) return null
        hasLooked = true
        return drafts.newest()?.takeIf { Key(it.locationId, it.path) !in open }
    }

    /** Ferry is left, and may be ended without another word. */
    fun keepAll() = open.values.forEach { it.keepNow() }

    /** The names of what has unsaved changes in a vault that locked. */
    private suspend fun lockOut(locationId: Long) {
        val gone = open.filterKeys { it.locationId == locationId }
        open -= gone.keys
        gone.values.forEach { it.lockOut() }
    }

    private fun moved(
        locationId: Long,
        from: String,
        to: String,
    ) {
        val text = open.remove(Key(locationId, from)) ?: return
        open[Key(locationId, to)] = text
    }
}
