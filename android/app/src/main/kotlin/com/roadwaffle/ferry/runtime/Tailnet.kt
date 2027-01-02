package com.roadwaffle.ferry.runtime

import uniffi.ferry_ffi.ConnectionSettings
import java.net.InetAddress

/**
 * Tailscale by arithmetic (SPEC §8.8): Ferry links nothing of Tailscale's. It compares the addresses of this
 * phone's VPN, and a server's name, with the two ranges and the ending that Tailscale uses.
 */
internal object Tailnet {
    /** Whether a server is reached over Tailscale. Takes what a person types: a host, one with a port, or a URL. */
    fun isHost(typed: String): Boolean {
        val name = bareHost(typed).lowercase().trimEnd('.')
        return name.endsWith(".ts.net") || isAddress(name)
    }

    /** Whether an address is in `100.64.0.0/10` or `fd7a:115c:a1e0::/48`. Never looks up a name. */
    fun isAddress(text: String): Boolean {
        val plain = text.substringBefore('%')
        // Only digits and dots, or something with colons, is read without asking a server.
        val isNumber = ':' in plain || FOUR.matches(plain)
        if (!isNumber) return false
        val bytes = runCatching { InetAddress.getByName(plain).address }.getOrNull() ?: return false
        return if (bytes.size == 4) {
            bytes[0].toInt() == 100 && bytes[1].toInt() and 0xC0 == 0x40
        } else {
            bytes.take(SIX.size) == SIX
        }
    }

    private fun bareHost(typed: String): String {
        val rest =
            typed
                .trim()
                .substringAfter("://")
                .substringBefore('/')
                .substringAfterLast('@')
        return when {
            rest.startsWith("[") -> rest.drop(1).substringBefore(']')

            // One colon is a port; more is a bare IPv6 address.
            rest.count { it == ':' } == 1 -> rest.substringBefore(':')

            else -> rest
        }
    }

    private val FOUR = Regex("""\d{1,3}(\.\d{1,3}){3}""")
    private val SIX = listOf(0xfd, 0x7a, 0x11, 0x5c, 0xa1, 0xe0).map { it.toByte() }
}

/** What a connection has to do with Tailscale. */
internal enum class TailnetUse {
    NONE,

    /** Only its away address: at home it needs no Tailscale. */
    AWAY,

    /** Without Tailscale there is no server. */
    ONLY,
    ;

    companion object {
        fun of(settings: ConnectionSettings): TailnetUse =
            when (settings) {
                is ConnectionSettings.Smb -> {
                    of(settings.smb.host, settings.smb.awayHost)
                }

                is ConnectionSettings.Ssh -> {
                    of(settings.ssh.host, settings.ssh.awayHost)
                }

                is ConnectionSettings.WebDav -> {
                    only(settings.webdav.url)
                }

                is ConnectionSettings.S3 -> {
                    only(settings.s3.endpoint)
                }

                is ConnectionSettings.GoogleDrive -> {
                    NONE
                }
            }

        private fun of(
            host: String,
            away: String?,
        ) = when {
            Tailnet.isHost(host) -> ONLY
            away?.let(Tailnet::isHost) == true -> AWAY
            else -> NONE
        }

        private fun only(address: String?) = if (address?.let(Tailnet::isHost) == true) ONLY else NONE
    }
}
