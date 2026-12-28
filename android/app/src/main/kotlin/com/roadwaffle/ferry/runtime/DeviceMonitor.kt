package com.roadwaffle.ferry.runtime

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.os.BatteryManager
import android.os.Environment
import android.os.PowerManager
import android.os.StatFs
import androidx.core.content.ContextCompat
import uniffi.ferry_ffi.DeviceEnvironment
import uniffi.ferry_ffi.NetworkKind

/**
 * Tells the core the device's circumstances whenever they change (SPEC §15.4):
 * the network, power, Battery Saver, the addresses of VPN interfaces, by which
 * the core knows whether Tailscale is up (SPEC §8.8), and free space.
 */
class DeviceMonitor(
    private val context: Context,
    private val report: (DeviceEnvironment) -> Unit,
) {
    private val connectivity = context.getSystemService(ConnectivityManager::class.java)

    fun begin() {
        connectivity.registerDefaultNetworkCallback(
            object : ConnectivityManager.NetworkCallback() {
                override fun onLost(network: Network) = reportNow()

                override fun onCapabilitiesChanged(
                    network: Network,
                    capabilities: NetworkCapabilities,
                ) = reportNow()

                override fun onLinkPropertiesChanged(
                    network: Network,
                    properties: LinkProperties,
                ) = reportNow()
            },
        )
        val filter =
            IntentFilter().apply {
                addAction(Intent.ACTION_POWER_CONNECTED)
                addAction(Intent.ACTION_POWER_DISCONNECTED)
                addAction(PowerManager.ACTION_POWER_SAVE_MODE_CHANGED)
            }
        ContextCompat.registerReceiver(
            context,
            object : BroadcastReceiver() {
                override fun onReceive(
                    context: Context,
                    intent: Intent,
                ) = reportNow()
            },
            filter,
            ContextCompat.RECEIVER_NOT_EXPORTED,
        )
        reportNow()
    }

    fun reportNow() = report(read())

    private fun read(): DeviceEnvironment {
        val capabilities = connectivity.getNetworkCapabilities(connectivity.activeNetwork)
        return DeviceEnvironment(
            network = networkKind(capabilities),
            // Named networks need the location permission; not asked for yet.
            wifiName = null,
            onPower = context.getSystemService(BatteryManager::class.java).isCharging,
            lowPowerMode = context.getSystemService(PowerManager::class.java).isPowerSaveMode,
            tailscaleAddresses = vpnAddresses(),
            freeSpaceBytes =
                StatFs(Environment.getDataDirectory().path).availableBytes.toULong(),
        )
    }

    @Suppress("DEPRECATION") // The callbacks that replace it cannot answer "now".
    private fun vpnAddresses(): List<String> =
        connectivity.allNetworks
            .filter {
                connectivity.getNetworkCapabilities(it)?.hasTransport(NetworkCapabilities.TRANSPORT_VPN) == true
            }.flatMap { connectivity.getLinkProperties(it)?.linkAddresses.orEmpty() }
            .mapNotNull { it.address.hostAddress?.substringBefore('%') }

    companion object {
        fun networkKind(capabilities: NetworkCapabilities?): NetworkKind =
            when {
                capabilities == null -> NetworkKind.OFFLINE
                capabilities.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> NetworkKind.WIFI
                capabilities.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) -> NetworkKind.WIRED
                capabilities.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) -> NetworkKind.CELLULAR
                else -> NetworkKind.OTHER
            }
    }
}
