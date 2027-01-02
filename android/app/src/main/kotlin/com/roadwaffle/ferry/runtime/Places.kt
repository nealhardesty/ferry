package com.roadwaffle.ferry.runtime

import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.os.Environment
import android.telephony.TelephonyManager
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.words.parentPath
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import uniffi.ferry_ffi.ConnectionRecord
import uniffi.ferry_ffi.ConnectionSettings
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.FavouritePlace
import uniffi.ferry_ffi.LocationDraft
import uniffi.ferry_ffi.LocationKind
import uniffi.ferry_ffi.LocationRecord
import uniffi.ferry_ffi.SyncOverview
import uniffi.ferry_ffi.VaultRecord
import uniffi.ferry_ffi.VaultStatus
import java.io.File

/** The phone's shared storage: what every file manager shows, and Ferry may once it is allowed. */
interface DeviceStorage {
    val root: File

    /** "This Phone", "This Tablet". */
    val name: String

    /** How the folder Ferry makes for a hidden sync is named. */
    fun hiddenName(folder: String): String

    /** Whether All Files Access is on (SPEC §20.2). */
    fun isAllowed(): Boolean

    /** The SD cards and USB drives that are in now. */
    fun volumes(): List<Volume> = emptyList()

    /** One was put in or taken out. */
    val volumeChanges: Flow<Unit> get() = emptyFlow()

    /** The ID of the card or drive a path is on, whether it is in or not; `null` for the phone's own storage. */
    fun volumeOf(path: String): String? = VolumePath.idOf(path)
}

class PhoneStorage(
    private val context: Context,
) : DeviceStorage {
    private val cards = AndroidVolumes(context)

    override fun volumes() = cards.now()

    override val volumeChanges: Flow<Unit> get() = cards.changes

    override val root: File get() = Environment.getExternalStorageDirectory()

    override val name: String
        get() {
            val tablet =
                isTablet(
                    context.resources.configuration.smallestScreenWidthDp,
                    folds = context.packageManager.hasSystemFeature(PackageManager.FEATURE_SENSOR_HINGE_ANGLE),
                    makesCalls = makesCalls(),
                )
            return context.getString(if (tablet) R.string.place_this_tablet else R.string.place_this_phone)
        }

    override fun hiddenName(folder: String) = context.getString(R.string.place_hidden_name, folder)

    override fun isAllowed() = Environment.isExternalStorageManager()

    /** Whether it is made for calls. A tablet with a SIM card for data alone is not. */
    private fun makesCalls(): Boolean {
        val telephony = context.getSystemService(TelephonyManager::class.java) ?: return false
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.VANILLA_ICE_CREAM) {
            telephony.isDeviceVoiceCapable
        } else {
            @Suppress("DEPRECATION")
            telephony.isVoiceCapable
        }
    }
}

private const val TABLET_WIDTH_DP = 600

/** A phone that unfolds is as wide as a tablet while it is open, and stays a phone. */
internal fun isTablet(
    smallestWidthDp: Int,
    folds: Boolean,
    makesCalls: Boolean,
): Boolean = smallestWidthDp >= TABLET_WIDTH_DP && !folds && !makesCalls

/** What Browse and the syncs list, as the core last said it. */
data class PlacesState(
    val loaded: Boolean = false,
    /** Every location, the hidden ones of syncs included. */
    val all: List<LocationRecord> = emptyList(),
    val connections: Map<Long, ConnectionRecord> = emptyMap(),
    val favourites: List<FavouritePlace> = emptyList(),
    /** Part of this state, so that a vault that locks changes it like anything else. */
    val vaults: List<VaultStatus> = emptyList(),
    /** The locations that are repositories. */
    val repositories: Set<Long> = emptySet(),
    val storageAllowed: Boolean = false,
    /** The SD cards and USB drives that are in now. */
    val volumes: List<Volume> = emptyList(),
    /** Of those, the drives that can be read only once Ferry has started again ([startAgain]). */
    val closed: List<Volume> = emptyList(),
    /** What is on a card or a drive, with its ID: locations, folders in them, and the insides of vaults kept there. */
    val onCards: Map<Long, String> = emptyMap(),
    /** Those whose card or drive is not in. */
    val away: Set<Long> = emptySet(),
) {
    /** The places a person added (SPEC §16.5), whether they can be reached or not. */
    val known: List<LocationRecord> = all.filter(::isListed)

    /** The ones to go to: a card that is not in is left out until it is back. */
    val listed: List<LocationRecord> = known.filter { it.id !in away }

    /**
     * Whether it is on something that can be pulled out at any moment. None of it is synced: a listing cut short by
     * that reads like files the person deleted, and the core cannot tell the two apart yet (SPEC §7).
     */
    fun isOnCard(id: Long): Boolean = id in onCards

    /** The core hides a folder inside another place, as a sync's is. A repository is a place, wherever it is kept. */
    private fun isListed(location: LocationRecord) = !location.hidden || location.id in repositories

    fun location(id: Long): LocationRecord? = all.firstOrNull { it.id == id }

    /**
     * Whether the folder somebody is in may be written down for the next launch: not one inside a vault, whose
     * names are kept off the device (SPEC §10.5), nor one of a place that is not known.
     */
    fun mayRemember(id: Long): Boolean {
        val above = generateSequence(location(id)) { it.parentLocationId?.let(::location) }.take(all.size + 1).toList()
        return above.isNotEmpty() && above.none { it.kind == LocationKind.VAULT || it.vaultId != null }
    }

    /** Whether a folder of this place can be opened: it is there, its card is in, and no vault around it is locked. */
    fun canOpen(id: Long): Boolean {
        val around = generateSequence(location(id)) { it.parentLocationId?.let(::location) }.take(all.size + 1).toList()
        return around.isNotEmpty() && id !in away &&
            vaults.none { vault -> !vault.unlocked && around.any { it.id == vault.vault.locationId } }
    }

    /** How a location is named everywhere: "NAS", "NAS › Photos/2026". */
    fun name(
        id: Long,
        removed: String = "",
    ): String {
        val location = location(id) ?: return removed
        if (isListed(location)) return location.name
        val parent = known.firstOrNull { it.id == location.parentLocationId }?.name ?: removed
        val folder = location.folder
        return if (folder.isEmpty()) parent else "$parent › $folder"
    }

    /** A folder with the place it is in: "NAS › Photos/2026". */
    fun describe(
        id: Long,
        path: String,
    ): String = if (path.isEmpty()) name(id) else "${name(id)} › $path"

    /** Where a folder is, for the line under its name: "NAS › Photos". */
    fun above(
        id: Long,
        path: String,
    ): String = describe(id, parentPath(path))

    /** Whether its files are on this device, also as the encrypted ones of a vault kept here. */
    fun isHere(id: Long): Boolean {
        val location = location(id) ?: return false
        if (location.kind == LocationKind.DEVICE) return true
        val vault = vaults.firstOrNull { it.vault.locationId == id || it.vault.id == location.vaultId } ?: return false
        return location(vault.vault.storageLocationId)?.kind == LocationKind.DEVICE
    }

    /** S3 has no folders of its own: one is there once something is in it (SPEC §8). */
    fun keepsEmptyFolders(id: Long): Boolean =
        connections[location(id)?.connectionId]?.settings !is ConnectionSettings.S3

    /** Whether only a server's shares are at the top of this place, so that all of it cannot be a side (SPEC §8.11). */
    fun isShareTop(location: LocationRecord): Boolean {
        val settings = connections[location.connectionId]?.settings
        return settings is ConnectionSettings.Smb && settings.smb.share.isEmpty() && location.path.isEmpty()
    }
}

/** Whether a vault is the one asked for: its inside, or the folder its encrypted files are in. */
fun PlacesState.holds(
    vault: VaultRecord,
    locationId: Long,
    path: String,
): Boolean {
    if (vault.locationId == locationId || (vault.storageLocationId == locationId && path.isEmpty())) return true
    val storage = location(vault.storageLocationId) ?: return false
    return storage.hidden && storage.parentLocationId == locationId && storage.folder == path.trim('/')
}

/** The locked vault a sync waits for: one of its folders is in it. */
fun PlacesState.lockedVault(sync: SyncOverview): VaultStatus? =
    (listOf(sync.sync.settings.hubLocationId) + sync.targets.map { it.locationId }).firstNotNullOfOrNull { id ->
        val location = location(id)
        val inside = if (location?.hidden == true) location.parentLocationId else id
        vaults.firstOrNull { !it.unlocked && it.vault.locationId == inside }
    }

/**
 * Whether none of these places can be on the local network: this phone's own storage, Google Drive, and a vault kept
 * in one of them.
 */
fun PlacesState.areOffLocalNetwork(locationIds: List<Long>): Boolean =
    locationIds.all { id ->
        val location = underVaults(id)
        location?.kind == LocationKind.DEVICE ||
            connections[location?.connectionId]?.settings is ConnectionSettings.GoogleDrive
    }

/** Where the files of a place really are: for the inside of a vault, the folder that holds the encrypted ones. */
private fun PlacesState.underVaults(id: Long): LocationRecord? =
    generateSequence(location(id)) { at ->
        val inside = if (at.hidden) at.parentLocationId else at.id
        vaults.firstOrNull { it.vault.locationId == inside }?.let { location(it.vault.storageLocationId) }
    }.take(all.size + 1).lastOrNull()

/** Every place a sync touches. */
val SyncOverview.ends: List<Long> get() = listOf(sync.settings.hubLocationId) + targets.map { it.locationId }

/** The path of a sync's folder inside its place; empty for a place itself. */
val LocationRecord.folder: String get() = if (hidden) parentPath.orEmpty().trim('/') else ""

/** Keeps the list of places in step with the core. */
class Places(
    private val core: CoreInterface,
    private val events: Flow<Event>,
    private val scope: CoroutineScope,
    private val storage: DeviceStorage,
    private val folders: AppFolders,
) {
    private val mutableState = MutableStateFlow(PlacesState())
    val state: StateFlow<PlacesState> = mutableState.asStateFlow()
    private val adding = Mutex()
    private val reading = Mutex()

    fun begin() {
        scope.launch {
            events.collect { event ->
                when (event) {
                    is Event.DefinitionsChanged, is Event.ConnectionStateChanged, is Event.Missed,
                    is Event.VaultLocked, is Event.VaultUnlocked,
                    -> reload()

                    else -> Unit
                }
            }
        }
        scope.launch { returned() }
        scope.launch {
            storage.volumeChanges.onEach { gone() }.conflate().collect {
                returned()
                // Android says so a moment before the files can be read.
                repeat(CARD_TRIES) {
                    if (!storage.isAllowed() || cardsWaiting().isEmpty()) return@collect
                    delay(CARD_PAUSE_MS)
                    returned()
                }
            }
        }
    }

    /**
     * What is on a card that goes is away at once, without asking the core, which may be busy with that very card:
     * its files have to be closed within seconds ([CardSignal]).
     */
    private fun gone() {
        val there = storage.volumes().map { it.id }.toSet()
        mutableState.update { now -> now.copy(away = now.away + now.onCards.filterValues { it !in there }.keys) }
    }

    /** Ferry came to the front: the permission may have been given or taken away meanwhile. */
    suspend fun returned() {
        // The phone first, or Browse would say for a moment that there is nothing.
        if (storage.isAllowed()) {
            quietly { if (storage.root.path !in leftOut()) phone() }
            quietly { cards() }
        }
        reload()
    }

    /** The cards and drives that are in and not in Ferry, though nobody took them out of it. */
    private suspend fun cardsWaiting(): List<Volume> {
        val there = core.locations().filter { it.kind == LocationKind.DEVICE && !it.hidden }.map { it.path }
        val leftOut = leftOut()
        return storage.volumes().filter { it.root.path !in there && it.root.path !in leftOut }
    }

    /** Every card and drive that is in becomes a location by itself. One that was there keeps its own, and its name. */
    private suspend fun cards() {
        cardsWaiting().forEach { quietly { card(it) } }
        val there = core.locations().filter { it.kind == LocationKind.DEVICE && !it.hidden }
        for (card in storage.volumes()) {
            val location = there.firstOrNull { it.path == card.root.path } ?: continue
            // The switch on a card's side was moved, or Android mounts it another way now.
            if (core.isWritable(location.id) != card.writable) quietly { core.probeLocation(location.id).wait() }
        }
    }

    /** A card or a drive as a location, also one that was taken out of Ferry. */
    suspend fun card(card: Volume): LocationRecord =
        adding.withLock {
            val path = card.root.path
            leftOut(leftOut() - path)
            val all = core.locations()
            all.firstOrNull { it.kind == LocationKind.DEVICE && !it.hidden && it.path == path } ?: run {
                val names = all.map { it.name }.toSet()
                // Two cards of one maker have one name.
                val name = FolderNames.free(card.name) { it in names }
                core.addLocation(deviceDraft(name, path, create = false)).also { reload() }
            }
        }

    /** What comes back by itself stays away once a person took it out of Ferry, until Add Location brings it back. */
    suspend fun leave(ids: List<Long>) {
        val paths = ids.mapNotNull { state.value.location(it) }.filter(::comesBack).map { it.path }
        if (paths.isNotEmpty()) adding.withLock { leftOut(leftOut() + paths) }
    }

    /** This phone's storage, and a card or a drive as a whole: Ferry adds them itself. */
    fun comesBack(location: LocationRecord): Boolean =
        isWholePhone(location) || (location.kind == LocationKind.DEVICE && !location.hidden && isCard(location))

    private fun isCard(location: LocationRecord) = storage.volumeOf(location.path) != null

    private suspend fun leftOut(): Set<String> =
        core
            .settingText(LEFT_OUT)
            .orEmpty()
            .lines()
            .filter { it.isNotEmpty() }
            .toSet()

    private suspend fun leftOut(paths: Set<String>) {
        if (paths != leftOut()) core.setSettingText(LEFT_OUT, paths.sorted().joinToString("\n"))
    }

    /** One at a time: of two at once, the one that read first could finish last and put back what was. */
    suspend fun reload() = reading.withLock { read() }

    private suspend fun read() {
        val fresh =
            runCatching {
                val all = core.locations()
                val vaults = core.vaults()
                val volumes = storage.volumes()
                val cards = CardPlaces.of(all, vaults, volumes, storage::volumeOf)
                PlacesState(
                    loaded = true,
                    all = all,
                    connections = core.connections().associateBy { it.id },
                    favourites = core.favourites(),
                    vaults = vaults,
                    repositories = core.repos().map { it.locationId }.toSet(),
                    storageAllowed = storage.isAllowed(),
                    volumes = volumes,
                    closed = volumes.filter { it.isUsb && storage.isAllowed() && !it.root.canRead() },
                    onCards = cards.ids,
                    away = cards.away,
                )
            }.getOrNull()
        // What is known stays on screen when the core cannot say.
        mutableState.update { fresh ?: it.copy(storageAllowed = storage.isAllowed()) }
    }

    /** The phone's own storage as a location, made the first time it may be. */
    suspend fun phone(): LocationRecord =
        adding.withLock {
            val path = storage.root.path
            leftOut(leftOut() - path)
            core.locations().firstOrNull { it.kind == LocationKind.DEVICE && !it.hidden && it.path == path }
                ?: core.addLocation(deviceDraft(storage.name, path, create = false)).also { reload() }
        }

    /**
     * A folder called Ferry in the phone's storage holds the folders syncs bring down; a new one in it for this
     * sync. A name that is there is never used again: what an old folder still holds would be sent to the other one.
     */
    suspend fun newVisibleFolder(name: String): LocationRecord {
        val phone = phone()
        return adding.withLock {
            val folder = FolderNames.free(name) { File(storage.root, "$OWN_FOLDER/$it").exists() }
            core.addSyncFolder(phone.id, "$OWN_FOLDER/$folder", createFolder = true)
        }
    }

    /** The folder called Ferry, once Ferry may use the phone's storage. */
    fun ownFolder(known: PlacesState): QuickPlace? =
        known.listed.firstOrNull(::isWholePhone)?.let { QuickPlace(it.id, OWN_FOLDER) }

    /** A folder only Ferry can see: the exception, chosen on purpose. */
    suspend fun newHiddenFolder(name: String): LocationRecord =
        adding.withLock {
            val taken = core.locations().map { it.path }.toSet()
            val folder = FolderNames.free(name) { File(folders.hidden, it).path in taken }
            val path = File(folders.hidden, folder).path
            core.addLocation(deviceDraft(storage.hiddenName(folder), path, create = true)).also { reload() }
        }

    /** What a move could not take back stays where it can be found: a folder only Ferry sees needs a place for that. */
    suspend fun keepHidden(folder: File) {
        if (folder.parentFile != folders.hidden) return
        adding.withLock {
            if (core.locations().any { it.path == folder.path }) return
            core.addLocation(deviceDraft(storage.hiddenName(folder.name), folder.path, create = false))
        }
    }

    fun isHiddenFromOthers(location: LocationRecord): Boolean =
        location.kind == LocationKind.DEVICE && location.path.startsWith(folders.hidden.path)

    /** Whether this is all of the phone's shared storage, which is too much to be one folder of a sync. */
    fun isWholePhone(location: LocationRecord): Boolean =
        location.kind == LocationKind.DEVICE && location.path.trimEnd('/') == storage.root.path

    private fun deviceDraft(
        name: String,
        path: String,
        create: Boolean,
    ) = LocationDraft(
        name = name,
        connectionId = null,
        path = path,
        bookmark = null,
        createFolder = create,
        probe = true,
    )

    companion object {
        const val OWN_FOLDER = "Ferry"
        private const val LEFT_OUT = "app.places-left-out"
        private const val CARD_TRIES = 5
        private const val CARD_PAUSE_MS = 1_000L
    }
}

/** Names for folders Ferry makes. */
object FolderNames {
    private val refused = Regex("[/\\\\:*?\"<>|\\p{Cntrl}]")

    /** The name with what a phone's storage cannot hold replaced. */
    fun safe(name: String): String {
        val clean = name.replace(refused, "-").trim().trimEnd('.')
        return clean.ifEmpty { "Sync" }
    }

    /** The name, or the name and a number when it is taken. */
    fun free(
        name: String,
        isTaken: (String) -> Boolean,
    ): String {
        val base = safe(name)
        return (sequenceOf(base) + generateSequence(2) { it + 1 }.map { "$base $it" }).first { !isTaken(it) }
    }
}
