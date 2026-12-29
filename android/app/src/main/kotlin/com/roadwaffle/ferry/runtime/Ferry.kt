package com.roadwaffle.ferry.runtime

import android.content.Context
import androidx.annotation.Keep
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.asSharedFlow
import uniffi.ferry_ffi.Core
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.EventListener
import uniffi.ferry_ffi.EventSubscription
import java.util.TimeZone

/** The running core and what is made once beside it. Every screen is given this. */
class Ferry(
    context: Context,
    private val live: Core,
    val folders: AppFolders,
    scope: CoroutineScope,
) {
    val core: CoreInterface get() = live

    private val mutableEvents =
        MutableSharedFlow<Event>(extraBufferCapacity = 4096, onBufferOverflow = BufferOverflow.DROP_OLDEST)
    val events: SharedFlow<Event> = mutableEvents.asSharedFlow()

    // Letting go of this ends the subscription. Nothing reads it, so without @Keep the release build
    // leaves the field out, and some seconds later no screen hears of any change.
    @Keep
    private var subscription: EventSubscription? = null

    val device = DeviceMonitor(context) { live.reportEnvironment(it) }
    val places = Places(core, events, scope, PhoneStorage(context), folders)
    val syncs = Syncs(core, events, scope, places)

    fun begin() {
        // The engine is built with this on first use: before anything syncs.
        live.setUtcOffsetMinutes(TimeZone.getDefault().getOffset(System.currentTimeMillis()) / MILLIS_IN_MINUTE)
        subscription =
            live.subscribe(
                object : EventListener {
                    override fun onEvent(event: Event) {
                        mutableEvents.tryEmit(event)
                    }
                },
            )
        device.begin()
        places.begin()
        syncs.begin()
    }

    private companion object {
        const val MILLIS_IN_MINUTE = 60_000
    }
}
