package com.roadwaffle.ferry.runtime

import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test
import java.net.InetAddress

/** Which address of a server found on the network goes into the form. */
class ServerAddressTest {
    private val numbers = listOf("fe80::1", "fd00::12", "192.168.1.20").map(InetAddress::getByName)

    private fun of(
        service: String,
        host: String?,
        addresses: List<InetAddress> = numbers,
        known: Map<String, String> = emptyMap(),
    ) = runBlocking {
        ServerAddress.of(service, host, addresses) { name ->
            listOfNotNull(known[name]?.let(InetAddress::getByName))
        }
    }

    @Test
    fun `a name that leads to the server is kept, since numbers change`() {
        assertEquals("nas.local", of("Attic NAS", "nas", known = mapOf("nas.local" to "192.168.1.20")))
        assertEquals("nas.local", of("Attic NAS", "nas.local.", known = mapOf("nas.local" to "192.168.1.20")))
        assertEquals("Attic-NAS.local", of("Attic NAS", null, known = mapOf("Attic-NAS.local" to "fd00::12")))
    }

    @Test
    fun `a name that leads nowhere or to something else is not`() {
        assertEquals("192.168.1.20", of("Attic NAS", "nas"))
        assertEquals("192.168.1.20", of("Attic NAS", "nas", known = mapOf("nas.local" to "192.168.1.99")))
    }

    @Test
    fun `an address that only means something on one network is the last choice`() {
        assertEquals("fd00:0:0:0:0:0:0:12", of("Attic NAS", null, numbers.take(2)))
        assertEquals("Attic-NAS.local", of("Attic NAS", null, numbers.take(1)))
        assertEquals("nas.local", of("Attic NAS", "nas", emptyList()))
    }

    @Test
    fun `a service's name becomes a host's name`() {
        assertEquals("Annes-MacBook.local", ServerAddress.guess("Anne’s MacBook"))
        assertEquals("DS-2.local", ServerAddress.guess("DS-2"))
        assertEquals("???.local", ServerAddress.guess("???"))
    }
}
