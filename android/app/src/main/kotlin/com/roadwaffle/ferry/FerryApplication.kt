package com.roadwaffle.ferry

import android.app.Application
import com.roadwaffle.ferry.runtime.CardSignal
import com.roadwaffle.ferry.runtime.FerryRuntime
import com.roadwaffle.ferry.runtime.Visibility

/** Holds what the app has one of for as long as the process lives. */
class FerryApplication : Application() {
    lateinit var runtime: FerryRuntime
        private set

    override fun onCreate() {
        super.onCreate()
        registerActivityLifecycleCallbacks(Visibility)
        CardSignal.ignore()
        runtime = FerryRuntime(this)
        runtime.start()
    }
}
