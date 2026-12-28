package com.roadwaffle.ferry

import android.app.Application
import com.roadwaffle.ferry.runtime.FerryRuntime

/** Holds what the app has one of for as long as the process lives. */
class FerryApplication : Application() {
    lateinit var runtime: FerryRuntime
        private set

    override fun onCreate() {
        super.onCreate()
        runtime = FerryRuntime(this)
        runtime.start()
    }
}
