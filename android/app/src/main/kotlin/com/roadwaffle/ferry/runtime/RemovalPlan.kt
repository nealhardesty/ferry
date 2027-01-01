package com.roadwaffle.ferry.runtime

import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext
import uniffi.ferry_ffi.ConnectionRecord
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.LocationKind
import uniffi.ferry_ffi.LocationRecord
import uniffi.ferry_ffi.SyncOverview
import uniffi.ferry_ffi.VaultRecord

/** What a person asked to take out of Ferry. */
sealed interface Removing {
    val id: Long

    data class Location(
        override val id: Long,
    ) : Removing

    data class Connection(
        override val id: Long,
    ) : Removing

    data class Vault(
        override val id: Long,
    ) : Removing
}

/**
 * Something that leaves Ferry together with what depends on it (SPEC §16.2, "Removing never dead-ends").
 * The core refuses to remove a location that a sync or a vault uses, and a connection with locations on it, so
 * one question says what goes along and all of it goes, what depends on others first. No file is touched.
 */
data class RemovalPlan(
    val what: Removing,
    val name: String,
    /** In the order they go, and after them the connection. */
    val syncs: List<Named> = emptyList(),
    /** Kept on what goes; not the vault that was asked for. */
    val vaults: List<Named> = emptyList(),
    /** What was asked for is among them, when it is a location. */
    val locations: List<Named> = emptyList(),
    /** The core takes these out with the location they are in. */
    val repositories: List<Named> = emptyList(),
    /** The syncs that run now, and are stopped first. */
    val running: List<Named> = emptyList(),
    val connection: ConnectionRecord? = null,
) {
    data class Named(
        val id: Long,
        val name: String,
    )

    enum class Kind { SYNC, VAULT, LOCATION, CONNECTION }

    /** One thing that goes. */
    data class Step(
        val kind: Kind,
        val id: Long,
        val name: String,
    )

    /** A removal that stopped on the way: it can be tried again, and what went stays gone. */
    class Stopped(
        val removed: List<Step>,
        val left: List<Step>,
        cause: Throwable,
    ) : Exception(cause)

    /** The locations beside the one that was asked for. */
    val otherLocations: List<Named> get() = locations.filter { what != Removing.Location(it.id) }

    val steps: List<Step> get() {
        val asked = if (what is Removing.Vault) listOf(Named(what.id, name)) else emptyList()
        return syncs.map { Step(Kind.SYNC, it.id, it.name) } +
            (vaults + asked).map { Step(Kind.VAULT, it.id, it.name) } +
            locations.map { Step(Kind.LOCATION, it.id, it.name) } +
            listOfNotNull(connection).map { Step(Kind.CONNECTION, it.id, it.name) }
    }

    /**
     * Does it, and once begun does it to the end, also when the screen that asked is closed. What the syncs moved
     * to their trash stays there: removing a location is no reason to delete anything.
     */
    suspend fun carryOut(
        core: CoreInterface,
        removeConnection: suspend (ConnectionRecord) -> Unit,
    ) = withContext(NonCancellable) {
        val steps = steps
        steps.forEachIndexed { index, step ->
            try {
                when (step.kind) {
                    Kind.SYNC -> {
                        core.runningSyncs().filter { it.syncId() == step.id }.forEach {
                            it.cancel()
                            runCatching { it.wait() }
                        }
                        core.removeSync(step.id, emptyTrash = false)
                    }

                    Kind.VAULT -> {
                        core.removeVault(step.id)
                    }

                    Kind.LOCATION -> {
                        if (core.locations().any { it.id == step.id }) core.removeLocation(step.id)
                    }

                    Kind.CONNECTION -> {
                        removeConnection(checkNotNull(connection))
                    }
                }
            } catch (error: Exception) {
                throw Stopped(steps.take(index), steps.drop(index), error)
            }
        }
    }

    companion object {
        /** As things are now; `null` when what was asked for is gone. */
        suspend fun make(
            core: CoreInterface,
            what: Removing,
        ): RemovalPlan? =
            of(
                what,
                core.locations(),
                core.vaults().map { it.vault },
                core.syncs(),
                core.connections(),
                core.repos().associate { it.locationId to it.name },
                core.runningSyncs().map { it.syncId() }.toSet(),
            )

        fun of(
            what: Removing,
            all: List<LocationRecord>,
            allVaults: List<VaultRecord>,
            allSyncs: List<SyncOverview>,
            connections: List<ConnectionRecord>,
            repositories: Map<Long, String> = emptyMap(),
            running: Set<Long> = emptySet(),
        ): RemovalPlan? {
            val connection = connections.firstOrNull { what == Removing.Connection(it.id) }
            val asked = allVaults.firstOrNull { what == Removing.Vault(it.id) }
            val name =
                when (what) {
                    is Removing.Location -> all.firstOrNull { it.id == what.id }?.name
                    is Removing.Connection -> connection?.name
                    is Removing.Vault -> asked?.name
                } ?: return null
            val queue =
                ArrayDeque(
                    when (what) {
                        is Removing.Location -> all.filter { it.id == what.id }
                        is Removing.Connection -> all.filter { it.connectionId == what.id }
                        is Removing.Vault -> all.filter { it.id == asked?.locationId }
                    },
                )
            // Everything that hangs from it: folders that are sides of syncs, vaults kept there, and their insides.
            val going = linkedMapOf<Long, LocationRecord>()
            val vaults = linkedSetOf<VaultRecord>()
            while (queue.isNotEmpty()) {
                val next = queue.removeFirst()
                if (going.put(next.id, next) != null) continue
                queue += all.filter { it.parentLocationId == next.id }
                val kept = allVaults.filter { it.storageLocationId == next.id && it != asked }
                vaults += kept
                queue += all.filter { inside -> kept.any { it.locationId == inside.id } }
            }
            val used = allSyncs.filter { sync -> sync.ends.any { it in going } }
            val named = { sync: SyncOverview -> Named(sync.sync.id, sync.sync.settings.name) }
            return RemovalPlan(
                what,
                name,
                used.map(named),
                // The ones inside others first.
                vaults.toList().asReversed().map { Named(it.id, it.name) },
                // The inside of a vault goes with the vault, and a sync's hidden folder by itself once no sync uses it.
                going.values
                    .toList()
                    .asReversed()
                    .filter { !it.hidden && it.kind != LocationKind.VAULT }
                    .map { Named(it.id, it.name) },
                going.keys.mapNotNull { id -> repositories[id]?.let { Named(id, it) } },
                used.filter { it.running || it.sync.id in running }.map(named),
                connection,
            )
        }
    }
}
