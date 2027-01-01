package com.roadwaffle.ferry.runtime

import android.annotation.SuppressLint
import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withTimeoutOrNull
import java.net.Inet4Address
import java.net.InetAddress
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executor
import kotlin.coroutines.resume
import kotlin.time.Duration.Companion.seconds

/** A file server that announces itself on the local network (SPEC §8.3, "Finding servers"). */
data class FoundServer(
    /** What the server calls itself, such as "Attic NAS". */
    val name: String,
    /** What goes in the form: a name that was tried and leads to it, or else its number. */
    val address: String,
    val port: Int,
)

interface ServerDiscovery {
    /** The servers found so far, again whenever that changes, for as long as somebody listens. */
    fun servers(): Flow<List<FoundServer>>
}

/** Asks Android for SMB servers. On Android 17 it hears nothing without the local network permission. */
class NetworkDiscovery(
    context: Context,
) : ServerDiscovery {
    private val manager = context.getSystemService(NsdManager::class.java)
    private val direct = Executor { it.run() }

    /** Before Android 14 one service is looked up at a time; a second question is refused. */
    private val one = Mutex()

    override fun servers(): Flow<List<FoundServer>> =
        callbackFlow {
            val found = ConcurrentHashMap<String, FoundServer>()
            val asking = ConcurrentHashMap<String, Job>()

            fun tell() {
                trySend(found.values.sortedBy { it.name.lowercase() })
            }
            val listener =
                object : NsdManager.DiscoveryListener {
                    override fun onServiceFound(service: NsdServiceInfo) {
                        val name = service.serviceName
                        // The same server on two networks is one server.
                        asking.computeIfAbsent(name) {
                            launch {
                                val known = withTimeoutOrNull(PATIENCE) { resolve(service) } ?: return@launch
                                found[name] = server(known)
                                tell()
                            }
                        }
                    }

                    override fun onServiceLost(service: NsdServiceInfo) {
                        asking.remove(service.serviceName)?.cancel()
                        if (found.remove(service.serviceName) != null) tell()
                    }

                    override fun onDiscoveryStarted(type: String) = Unit

                    override fun onDiscoveryStopped(type: String) = Unit

                    override fun onStartDiscoveryFailed(
                        type: String,
                        code: Int,
                    ) {
                        channel.close()
                    }

                    override fun onStopDiscoveryFailed(
                        type: String,
                        code: Int,
                    ) = Unit
                }
            manager.discoverServices(SMB, NsdManager.PROTOCOL_DNS_SD, listener)
            awaitClose { runCatching { manager.stopServiceDiscovery(listener) } }
        }

    private suspend fun server(service: NsdServiceInfo): FoundServer {
        val addresses =
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                service.hostAddresses
            } else {
                @Suppress("DEPRECATION")
                listOfNotNull(service.host)
            }
        val told = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.BAKLAVA) service.hostname else null
        val address = ServerAddress.of(service.serviceName, told, addresses, ::lookUp)
        return FoundServer(service.serviceName, address, service.port)
    }

    private suspend fun resolve(service: NsdServiceInfo): NsdServiceInfo? =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            resolveNow(service)
        } else {
            one.withLock { resolveOld(service) }
        }

    @SuppressLint("NewApi")
    private suspend fun resolveNow(service: NsdServiceInfo): NsdServiceInfo? =
        suspendCancellableCoroutine { waiting ->
            val callback =
                object : NsdManager.ServiceInfoCallback {
                    override fun onServiceUpdated(info: NsdServiceInfo) {
                        if (info.hostAddresses.isEmpty() || !waiting.isActive) return
                        waiting.resume(info)
                        runCatching { manager.unregisterServiceInfoCallback(this) }
                    }

                    override fun onServiceInfoCallbackRegistrationFailed(code: Int) {
                        if (waiting.isActive) waiting.resume(null)
                    }

                    override fun onServiceLost() = Unit

                    override fun onServiceInfoCallbackUnregistered() = Unit
                }
            manager.registerServiceInfoCallback(service, direct, callback)
            waiting.invokeOnCancellation { runCatching { manager.unregisterServiceInfoCallback(callback) } }
        }

    private suspend fun resolveOld(service: NsdServiceInfo): NsdServiceInfo? =
        suspendCancellableCoroutine { waiting ->
            @Suppress("DEPRECATION")
            manager.resolveService(
                service,
                object : NsdManager.ResolveListener {
                    override fun onServiceResolved(info: NsdServiceInfo) {
                        if (waiting.isActive) waiting.resume(info)
                    }

                    override fun onResolveFailed(
                        info: NsdServiceInfo,
                        code: Int,
                    ) {
                        if (waiting.isActive) waiting.resume(null)
                    }
                },
            )
        }

    /** Java's own lookup cannot be interrupted, so it is left behind when it takes too long. */
    private suspend fun lookUp(name: String): List<InetAddress> {
        val asked = CoroutineScope(Dispatchers.IO).async { InetAddress.getAllByName(name).toList() }
        return try {
            withTimeoutOrNull(LOOKUP) { asked.await() }.orEmpty()
        } catch (stopped: CancellationException) {
            throw stopped
        } catch (_: Exception) {
            emptyList()
        }
    }

    private companion object {
        const val SMB = "_smb._tcp"
        val PATIENCE = 10.seconds
        val LOOKUP = 3.seconds
    }
}

/** Which address of a found server Ferry keeps. */
object ServerAddress {
    /**
     * A name outlives the number a router gives out, so a name is taken when looking it up leads to this very
     * server. Not every Android finds names that end in `.local`; there it is the number.
     */
    suspend fun of(
        service: String,
        host: String?,
        addresses: List<InetAddress>,
        lookUp: suspend (String) -> List<InetAddress>,
    ): String {
        val names = listOfNotNull(host?.ifBlank { null }?.let(::local), guess(service)).distinct()
        val bare = addresses.map { it.address.toList() }
        names.firstOrNull { name -> lookUp(name).any { it.address.toList() in bare } }?.let { return it }
        // One that begins with fe80 means nothing without the network it was heard on.
        val best =
            addresses.firstOrNull { it is Inet4Address } ?: addresses.firstOrNull { !it.isLinkLocalAddress }
        return best?.hostAddress?.substringBefore('%') ?: names.first()
    }

    private fun local(host: String): String {
        val name = host.trimEnd('.')
        return if ('.' in name) name else "$name.local"
    }

    /** How macOS, Synology, QNAP and Samba make a host's name of the one a server announces. */
    fun guess(service: String): String {
        val name = service.replace(' ', '-').filter { it.isLetterOrDigit() || it == '-' }
        return name.ifEmpty { service } + ".local"
    }
}
