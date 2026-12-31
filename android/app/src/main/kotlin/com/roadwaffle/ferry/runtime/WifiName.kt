package com.roadwaffle.ferry.runtime

import android.Manifest.permission.ACCESS_BACKGROUND_LOCATION
import android.Manifest.permission.ACCESS_FINE_LOCATION
import android.content.Context
import android.content.pm.PackageManager.PERMISSION_GRANTED
import android.net.wifi.WifiManager

/** The name of the Wi-Fi network, which Android tells only an app that may know where the phone is (SPEC §20.2). */
object WifiName {
    fun mayRead(context: Context) = context.checkSelfPermission(ACCESS_FINE_LOCATION) == PERMISSION_GRANTED

    /** Also while Ferry is closed, which is when most syncs run. */
    fun mayReadAlways(context: Context) =
        mayRead(context) && context.checkSelfPermission(ACCESS_BACKGROUND_LOCATION) == PERMISSION_GRANTED

    /** `null`: not on Wi-Fi, not allowed, or the phone's location is switched off. */
    @Suppress("DEPRECATION") // What replaces it answers later, and a sync that is due asks now.
    fun now(context: Context): String? {
        if (!mayRead(context)) return null
        return of(context.getSystemService(WifiManager::class.java)?.connectionInfo?.ssid)
    }

    /** Android puts a name in quotes; one without them is its own word for "unknown", or bytes that are no text. */
    fun of(told: String?): String? =
        told?.takeIf { it.length > 2 && it.startsWith('"') && it.endsWith('"') }?.drop(1)?.dropLast(1)
}
