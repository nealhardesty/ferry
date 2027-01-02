package com.roadwaffle.ferry.runtime

import android.content.Context
import androidx.annotation.Keep
import com.roadwaffle.ferry.ui.editor.Drafts
import com.roadwaffle.ferry.ui.editor.OpenTexts
import com.roadwaffle.ferry.ui.editor.TextFiles
import com.roadwaffle.ferry.ui.viewers.pdf.ReadingCaches
import com.roadwaffle.ferry.ui.viewers.pdf.ReadingOptions
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.coroutines.launch
import kotlinx.coroutines.plus
import uniffi.ferry_ffi.ConnectionRecord
import uniffi.ferry_ffi.Core
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.EventListener
import uniffi.ferry_ffi.EventSubscription
import uniffi.ferry_ffi.ItemPlace
import java.io.File
import java.util.TimeZone

/** The running core and what is made once beside it. Every screen is given this. */
class Ferry(
    private val context: Context,
    private val live: Core,
    val folders: AppFolders,
    private val scope: CoroutineScope,
) {
    private val mutableEvents =
        MutableSharedFlow<Event>(extraBufferCapacity = 4096, onBufferOverflow = BufferOverflow.DROP_OLDEST)
    val events: SharedFlow<Event> = mutableEvents.asSharedFlow()
    internal val vaults = OpenedVaults(live, scope, { transfers.state.value.active }) { mutableEvents.tryEmit(it) }

    /** The core for whoever shows something or asks for it: what is in a vault only once a person opened it. */
    val core: CoreInterface = GuardedCore(live, vaults)

    // Letting go of this ends the subscription. Nothing reads it, so without @Keep the release build
    // leaves the field out, and some seconds later no screen hears of any change.
    @Keep
    private var subscription: EventSubscription? = null

    val settings = SettingsStore(core, events, scope)
    val lock = AppLock(core, scope, PhoneOwner(context))
    val device = DeviceMonitor(context) { live.reportEnvironment(it) }
    private val storage = PhoneStorage(context)
    val places = Places(core, events, scope, storage, folders)
    val syncs = Syncs(core, events, scope, places)
    val folderMoves = FolderMoves(core, places, syncs, storage, folders, scope)
    val quick =
        QuickSyncs(
            core,
            places,
            syncs,
            scope,
            context.getSharedPreferences("one-tap", Context.MODE_PRIVATE),
            folderMoves::again,
        ) {
            Destination.pending.value = Destination.Review(it)
        }
    val skips = Skips(core, places, syncs, scope, quick::close)
    val repositories =
        Repositories(core, events, scope) { id, page ->
            Destination.pending.value = Destination.Repository(id, page)
        }
    val transfers =
        Transfers(
            core,
            events,
            scope,
            Inbox.folder(context),
            context.getSharedPreferences("transfers", Context.MODE_PRIVATE),
        )
    val thumbnails = Thumbnails(core, events, scope)
    val vaultFiles = VaultFiles(core, events, places.state, scope)

    /** A file that was opened from a list of Ferry's and is not there any more. The list offers to take it out. */
    val gone = MutableStateFlow<ItemPlace?>(null)
    val takenPages = TakenPages(core, File(folders.caches, "ops/pages"), scope)
    private val secrets = KeystoreSecretStore(folders.secrets, KeystoreKey())
    val drive = DriveSignIns(core, secrets, scope, context.packageName)
    internal val automation = Automation.on(context, core, syncs, secrets, places, transfers)

    /** Takes a connection out with what Ferry keeps for it: a password, or a Drive's sign-in. */
    suspend fun removeConnection(connection: ConnectionRecord) = drive.remove(connection)

    /** The texts that are open, and what was typed in them and not saved. */
    internal val texts =
        OpenTexts(
            TextFiles(core),
            Drafts(File(folders.support, "drafts"), places.state),
            places.state,
            scope + Dispatchers.Main.immediate,
        )

    internal val readingOptions = ReadingOptions(core, scope)
    internal val readingCaches = ReadingCaches(core, events, scope, folders.caches)

    /** Work that ends something and must not stop with the screen that asked for it. */
    fun launch(work: suspend () -> Unit) {
        scope.launch { quietly { work() } }
    }

    private val changes = ChangeWatcher(context, core, scope, storage)
    val notices = Notices(context, core, events, scope)
    private val wakes = WakeLog(File(folders.support, "background/wakes.jsonl"))
    val background =
        Background(context, core, scope, syncs, transfers, repositories, device, changes, notices, wakes, vaults)
    val selfTest = SelfTest(core, events, scope)
    val welcome = Welcome(context, core)

    fun begin() {
        // The engine is built with this on first use: before anything syncs.
        tellTimeZone()
        subscription =
            live.subscribe(
                object : EventListener {
                    override fun onEvent(event: Event) {
                        if (vaults.hear(event)) mutableEvents.tryEmit(event)
                    }
                },
            )
        scope.launch { lock.begin() }
        settings.begin()
        scope.launch {
            settings.state
                .mapNotNull { it.text(Keys.THEME) }
                .distinctUntilChanged()
                .collect(context::wear)
        }
        launch { settings.fill(Keys.DEVICE_NAME, modelName()) }
        launch { automation.forgetNarrower() }
        device.begin()
        thumbnails.begin()
        places.begin()
        folderMoves.begin()
        vaultFiles.begin()
        texts.begin(events)
        readingCaches.begin()
        takenPages.begin()
        syncs.begin()
        transfers.begin()
        scope.launch {
            places.state
                .map { it.away }
                .distinctUntilChanged()
                .collect(transfers::away)
        }
        drive.begin()
        repositories.begin()
        notices.begin()
        // Before this process can be woken itself: what is still open was cut off with the one before.
        quietly { wakes.settle(Allowance.exits(context)) }
        background.begin()
    }

    /** "Every day at two" is two o'clock here: told at the start and before every wake, for summer time. */
    fun tellTimeZone() =
        live.setUtcOffsetMinutes(TimeZone.getDefault().getOffset(System.currentTimeMillis()) / MILLIS_IN_MINUTE)

    private companion object {
        const val MILLIS_IN_MINUTE = 60_000
    }
}
