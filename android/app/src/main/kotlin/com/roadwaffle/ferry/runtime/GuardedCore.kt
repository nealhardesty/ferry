package com.roadwaffle.ferry.runtime

import uniffi.ferry_ffi.ArchivePage
import uniffi.ferry_ffi.BrowseItem
import uniffi.ferry_ffi.BrowsePage
import uniffi.ferry_ffi.BrowseRequest
import uniffi.ferry_ffi.BrowseSort
import uniffi.ferry_ffi.ConflictChoice
import uniffi.ferry_ffi.CopiesRemoved
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.EntryPage
import uniffi.ferry_ffi.ErrorDetail
import uniffi.ferry_ffi.ExcludeOutcome
import uniffi.ferry_ffi.FerryException
import uniffi.ferry_ffi.FileEntry
import uniffi.ferry_ffi.FileJob
import uniffi.ferry_ffi.FileVersion
import uniffi.ferry_ffi.ItemPlace
import uniffi.ferry_ffi.ListRequest
import uniffi.ferry_ffi.LocationRecord
import uniffi.ferry_ffi.MergedListing
import uniffi.ferry_ffi.OpenFileJob
import uniffi.ferry_ffi.PlayableFile
import uniffi.ferry_ffi.ProbeRun
import uniffi.ferry_ffi.SaveMode
import uniffi.ferry_ffi.SaveResult
import uniffi.ferry_ffi.SaveStream
import uniffi.ferry_ffi.SearchRun
import uniffi.ferry_ffi.SelectionSize
import uniffi.ferry_ffi.SmallFile
import uniffi.ferry_ffi.StorageUsage
import uniffi.ferry_ffi.StoreThumbnail
import uniffi.ferry_ffi.SyncCreated
import uniffi.ferry_ffi.SyncCreatedSkipping
import uniffi.ferry_ffi.SyncDraft
import uniffi.ferry_ffi.SyncOverview
import uniffi.ferry_ffi.SyncPreview
import uniffi.ferry_ffi.SyncTarget
import uniffi.ferry_ffi.SyncWarning
import uniffi.ferry_ffi.TextComparison
import uniffi.ferry_ffi.ThumbnailRef
import uniffi.ferry_ffi.ThumbnailWait
import uniffi.ferry_ffi.UnskipOutcome
import uniffi.ferry_ffi.VaultCreateRequest
import uniffi.ferry_ffi.VaultSettings
import uniffi.ferry_ffi.VaultStatus

/**
 * The core as the screens have it: inside a vault that no person opened, it answers that the vault is locked, as it
 * does for one that is. Without this, only to look would open a vault whose password is kept for syncs (SPEC §10.5).
 * Runs, and what goes on by itself, pass.
 */
internal class GuardedCore(
    private val live: CoreInterface,
    private val vaults: OpenedVaults,
) : CoreInterface by live {
    private fun locked() = FerryException.Locked(ErrorDetail("vault.locked", false, null, null))

    /** While it goes on, the vault is not locked for want of use either. */
    private suspend fun <T> inside(
        vararg locations: Long,
        work: suspend () -> T,
    ): T {
        val around = locations.toList().mapNotNull { vaults.vaultAt(it) }
        if (around.isEmpty()) return work()
        if (!around.all(vaults::use)) throw locked()
        return vaults.working(work)
    }

    /** For a call that only begins something. */
    private fun <T> insideNow(
        vararg locations: Long,
        work: () -> T,
    ): T {
        if (!locations.toList().mapNotNull(vaults::vaultOf).all(vaults::use)) throw locked()
        return work()
    }

    /** Shows names out of every place of a sync. */
    private suspend fun <T> insideSync(
        sync: SyncOverview,
        work: suspend () -> T,
    ): T = inside(*sync.ends.toLongArray(), work = work)

    override suspend fun previewSync(syncId: Long): SyncPreview =
        insideSync(live.sync(syncId)) { live.previewSync(syncId) }

    override suspend fun mergedListing(
        pairId: Long,
        path: String,
    ): MergedListing {
        val sync = live.syncs().firstOrNull { one -> one.targets.any { it.pairId == pairId } }
        return if (sync ==
            null
        ) {
            live.mergedListing(pairId, path)
        } else {
            insideSync(sync) { live.mergedListing(pairId, path) }
        }
    }

    override suspend fun compareConflict(
        conflictId: Long,
        contextLines: UInt,
    ): TextComparison {
        val conflict = live.conflict(conflictId)
        return inside(
            conflict.hubLocationId,
            conflict.targetLocationId,
        ) { live.compareConflict(conflictId, contextLines) }
    }

    // Vaults: opened here, and nowhere else, by a person.

    override suspend fun vaults(): List<VaultStatus> = live.vaults().map(vaults::seen)

    override suspend fun vault(vaultId: Long): VaultStatus = vaults.seen(live.vault(vaultId))

    override suspend fun createVault(request: VaultCreateRequest): VaultStatus =
        vaults.opening { live.createVault(request) }

    override suspend fun unlockVault(
        vaultId: Long,
        password: String?,
        skipUnreadable: Boolean,
    ): VaultStatus = vaults.opening { live.unlockVault(vaultId, password, skipUnreadable) }

    /** A password that is to be kept has to open it first. */
    override suspend fun updateVault(
        vaultId: Long,
        settings: VaultSettings,
        password: String?,
    ): VaultStatus =
        if (settings.keepPassword && !password.isNullOrEmpty()) {
            vaults.opening { live.updateVault(vaultId, settings, password) }
        } else {
            vaults.seen(live.updateVault(vaultId, settings, password))
        }

    override fun lockVault(vaultId: Long): Boolean {
        vaults.leave(vaultId)
        return live.lockVault(vaultId)
    }

    override fun lockAllVaults(): UInt {
        vaults.leaveAll()
        return live.lockAllVaults()
    }

    override fun reportAppLock(locked: Boolean) {
        if (locked) vaults.leaveAll()
        live.reportAppLock(locked)
    }

    // Learned on the way, so that nothing has to be asked again.

    override suspend fun locations(): List<LocationRecord> = live.locations().onEach(vaults::learn)

    override suspend fun syncs(): List<SyncOverview> = live.syncs().onEach(vaults::learn)

    // May open a vault by itself, and shows nothing of it.

    override suspend fun resolveConflict(
        conflictId: Long,
        choice: ConflictChoice,
    ): Boolean = vaults.working { live.resolveConflict(conflictId, choice) }

    override suspend fun restoreTrash(
        pairId: Long,
        trashId: Long,
    ) = vaults.working { live.restoreTrash(pairId, trashId) }

    override suspend fun emptySyncTrash(syncId: Long): ULong = vaults.working { live.emptySyncTrash(syncId) }

    override suspend fun removeSync(
        syncId: Long,
        emptyTrash: Boolean,
    ) = vaults.working { live.removeSync(syncId, emptyTrash) }

    override suspend fun exclude(
        syncId: Long,
        pairId: Long?,
        path: String,
        isFolder: Boolean,
        removeCopies: Boolean,
    ): ExcludeOutcome = vaults.working { live.exclude(syncId, pairId, path, isFolder, removeCopies) }

    override suspend fun include(exclusionId: Long) = vaults.working { live.include(exclusionId) }

    override suspend fun removeSkippedCopies(
        syncId: Long,
        pairId: Long?,
        path: String,
    ): CopiesRemoved = vaults.working { live.removeSkippedCopies(syncId, pairId, path) }

    override suspend fun skipFolder(
        syncId: Long,
        pairId: Long?,
        path: String,
    ) = vaults.working { live.skipFolder(syncId, pairId, path) }

    override suspend fun unskipFolder(
        syncId: Long,
        pairId: Long?,
        path: String,
    ): UnskipOutcome = vaults.working { live.unskipFolder(syncId, pairId, path) }

    override suspend fun addSyncSkipping(
        draft: SyncDraft,
        skip: List<String>,
    ): SyncCreatedSkipping = vaults.working { live.addSyncSkipping(draft, skip) }

    override suspend fun addSync(draft: SyncDraft): SyncCreated = vaults.working { live.addSync(draft) }

    override suspend fun addSyncTarget(
        syncId: Long,
        locationId: Long,
    ): SyncTarget = vaults.working { live.addSyncTarget(syncId, locationId) }

    override suspend fun updateSync(
        syncId: Long,
        draft: SyncDraft,
    ): SyncOverview = vaults.working { live.updateSync(syncId, draft) }

    override suspend fun checkSyncFolders(
        hubLocationId: Long,
        targetLocationIds: List<Long>,
        except: Long?,
    ): List<SyncWarning> = vaults.working { live.checkSyncFolders(hubLocationId, targetLocationIds, except) }

    override suspend fun saveWorkingCopy(
        id: String,
        mode: SaveMode,
    ): SaveResult = vaults.working { live.saveWorkingCopy(id, mode) }

    override suspend fun discardWorkingCopy(id: String) = vaults.working { live.discardWorkingCopy(id) }

    // What is in a place, as a person reads and changes it.

    override suspend fun browse(request: BrowseRequest): BrowsePage =
        inside(request.locationId) { live.browse(request) }

    override suspend fun list(
        locationId: Long,
        path: String,
        request: ListRequest,
    ): EntryPage = inside(locationId) { live.list(locationId, path, request) }

    override suspend fun stat(
        locationId: Long,
        path: String,
    ): FileEntry = inside(locationId) { live.stat(locationId, path) }

    override suspend fun measure(
        locationId: Long,
        paths: List<String>,
    ): SelectionSize = inside(locationId) { live.measure(locationId, paths) }

    override suspend fun checksum(
        locationId: Long,
        path: String,
    ): String = inside(locationId) { live.checksum(locationId, path) }

    override fun search(
        locationId: Long,
        path: String,
        query: String,
        includeHidden: Boolean,
    ): SearchRun = insideNow(locationId) { live.search(locationId, path, query, includeHidden) }

    override suspend fun isWritable(locationId: Long): Boolean = inside(locationId) { live.isWritable(locationId) }

    override suspend fun locationUsage(id: Long): StorageUsage = inside(id) { live.locationUsage(id) }

    override suspend fun locationUsageAt(
        id: Long,
        path: String,
    ): StorageUsage = inside(id) { live.locationUsageAt(id, path) }

    override fun probeLocation(id: Long): ProbeRun = insideNow(id) { live.probeLocation(id) }

    override suspend fun addSyncFolder(
        locationId: Long,
        path: String,
        createFolder: Boolean,
    ): LocationRecord = inside(locationId) { live.addSyncFolder(locationId, path, createFolder) }

    override suspend fun createFolder(
        locationId: Long,
        path: String,
    ): FileEntry = inside(locationId) { live.createFolder(locationId, path) }

    override suspend fun newFile(
        locationId: Long,
        folder: String,
        name: String,
        contents: ByteArray,
    ): BrowseItem = inside(locationId) { live.newFile(locationId, folder, name, contents) }

    override suspend fun rename(
        locationId: Long,
        from: String,
        to: String,
    ): FileEntry = inside(locationId) { live.rename(locationId, from, to) }

    override fun delete(
        locationId: Long,
        path: String,
        recursive: Boolean,
    ): FileJob = insideNow(locationId) { live.delete(locationId, path, recursive) }

    override fun copy(
        fromLocationId: Long,
        fromPath: String,
        toLocationId: Long,
        toPath: String,
        overwrite: Boolean,
    ): FileJob =
        insideNow(fromLocationId, toLocationId) {
            live.copy(fromLocationId, fromPath, toLocationId, toPath, overwrite)
        }

    override fun upload(
        localPath: String,
        locationId: Long,
        path: String,
        overwrite: Boolean,
    ): FileJob = insideNow(locationId) { live.upload(localPath, locationId, path, overwrite) }

    override fun download(
        locationId: Long,
        path: String,
        localPath: String,
        overwrite: Boolean,
    ): FileJob = insideNow(locationId) { live.download(locationId, path, localPath, overwrite) }

    override fun openFile(
        locationId: Long,
        path: String,
    ): OpenFileJob = insideNow(locationId) { live.openFile(locationId, path) }

    override suspend fun readRange(
        locationId: Long,
        path: String,
        offset: ULong,
        length: ULong,
    ): ByteArray = inside(locationId) { live.readRange(locationId, path, offset, length) }

    override suspend fun readSmall(
        locationId: Long,
        path: String,
    ): SmallFile = inside(locationId) { live.readSmall(locationId, path) }

    override suspend fun writeSmall(
        locationId: Long,
        path: String,
        content: ByteArray,
        overwrite: Boolean,
    ): FileEntry = inside(locationId) { live.writeSmall(locationId, path, content, overwrite) }

    override suspend fun saveSmall(
        locationId: Long,
        path: String,
        bytes: ByteArray,
        opened: FileVersion,
        mode: SaveMode,
    ): SaveResult = inside(locationId) { live.saveSmall(locationId, path, bytes, opened, mode) }

    override suspend fun beginSave(
        locationId: Long,
        path: String,
        opened: FileVersion?,
        mode: SaveMode,
        size: ULong?,
    ): SaveStream = inside(locationId) { live.beginSave(locationId, path, opened, mode, size) }

    override suspend fun listArchive(
        archive: ItemPlace,
        innerPath: String,
        sort: BrowseSort?,
    ): ArchivePage = inside(archive.locationId) { live.listArchive(archive, innerPath, sort) }

    override suspend fun openArchiveEntry(
        archive: ItemPlace,
        entry: String,
    ): String = inside(archive.locationId) { live.openArchiveEntry(archive, entry) }

    override suspend fun compareFiles(
        leftLocationId: Long,
        leftPath: String,
        rightLocationId: Long,
        rightPath: String,
        contextLines: UInt,
    ): TextComparison =
        inside(leftLocationId, rightLocationId) {
            live.compareFiles(leftLocationId, leftPath, rightLocationId, rightPath, contextLines)
        }

    override suspend fun playAddress(
        locationId: Long,
        path: String,
    ): PlayableFile = inside(locationId) { live.playAddress(locationId, path) }

    override suspend fun thumbnail(
        locationId: Long,
        path: String,
        large: Boolean,
        size: ULong?,
        modifiedMs: Long?,
        version: String?,
        priority: Int,
    ): ThumbnailRef? =
        inside(locationId) { live.thumbnail(locationId, path, large, size, modifiedMs, version, priority) }

    override fun thumbnailWait(
        locationId: Long,
        path: String,
        large: Boolean,
        size: ULong?,
        modifiedMs: Long?,
        version: String?,
        priority: Int,
    ): ThumbnailWait =
        insideNow(locationId) {
            live.thumbnailWait(locationId, path, large, size, modifiedMs, version, priority)
        }

    override suspend fun storeHasThumbnails(locationId: Long): Boolean =
        inside(locationId) { live.storeHasThumbnails(locationId) }

    override suspend fun storeThumbnail(
        locationId: Long,
        path: String,
        large: Boolean,
    ): StoreThumbnail? = inside(locationId) { live.storeThumbnail(locationId, path, large) }
}
