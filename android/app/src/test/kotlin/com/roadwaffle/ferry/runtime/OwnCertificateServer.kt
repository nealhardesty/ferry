package com.roadwaffle.ferry.runtime

import java.io.BufferedInputStream
import java.io.File
import java.net.InetAddress
import java.security.KeyStore
import java.util.concurrent.CopyOnWriteArrayList
import javax.net.ssl.KeyManagerFactory
import javax.net.ssl.SSLContext
import kotlin.concurrent.thread

/**
 * A WebDAV server with one empty folder and a certificate it made itself, as a server at home has. The
 * certificate is new at every start, so a second one at the same port is the same server after its renewal.
 */
class OwnCertificateServer(
    folder: File,
    name: String,
    port: Int = 0,
) : AutoCloseable {
    private val socket =
        context(
            folder,
            name,
        ).serverSocketFactory.createServerSocket(port, 50, InetAddress.getByName("127.0.0.1"))
    val port: Int = socket.localPort
    val address = "https://127.0.0.1:${this.port}/"

    /** The requests that arrived: none as long as the certificate is not trusted. */
    val asked = CopyOnWriteArrayList<String>()

    init {
        thread(isDaemon = true) {
            while (!socket.isClosed) {
                val client = runCatching { socket.accept() }.getOrNull() ?: break
                thread(isDaemon = true) {
                    runCatching { client.use { answer(it.getInputStream().buffered(), it.getOutputStream()) } }
                }
            }
        }
    }

    private fun answer(
        input: BufferedInputStream,
        output: java.io.OutputStream,
    ) {
        val head = StringBuilder()
        while (!head.endsWith("\r\n\r\n")) {
            val next = input.read()
            if (next < 0) return
            head.append(next.toChar())
        }
        val length =
            Regex("(?i)content-length: *(\\d+)")
                .find(head)
                ?.groupValues
                ?.get(1)
                ?.toInt() ?: 0
        repeat(length) { input.read() }
        val line = head.lines().first()
        asked += line
        val (status, body) = if (line.startsWith("PROPFIND")) "207 Multi-Status" to FOLDER else "200 OK" to ""
        val bytes = body.toByteArray()
        output.write(
            (
                "HTTP/1.1 $status\r\nDAV: 1\r\nContent-Type: application/xml\r\n" +
                    "Content-Length: ${bytes.size}\r\nConnection: close\r\n\r\n"
            ).toByteArray() + bytes,
        )
    }

    override fun close() = socket.close()

    private companion object {
        const val PASSWORD = "made-up"
        const val FOLDER =
            """<?xml version="1.0"?><d:multistatus xmlns:d="DAV:"><d:response><d:href>/</d:href><d:propstat><d:prop>
<d:resourcetype><d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
</d:response></d:multistatus>"""

        fun context(
            folder: File,
            name: String,
        ): SSLContext {
            val store = File(folder, "$name.p12")
            val made =
                ProcessBuilder(
                    File(System.getProperty("java.home"), "bin/keytool").path,
                    "-genkeypair",
                    "-alias",
                    "own",
                    "-keyalg",
                    "EC",
                    "-groupname",
                    "secp256r1",
                    "-validity",
                    "30",
                    "-dname",
                    "CN=$name",
                    "-ext",
                    "SAN=ip:127.0.0.1",
                    "-storetype",
                    "PKCS12",
                    "-keystore",
                    store.path,
                    "-storepass",
                    PASSWORD,
                ).redirectErrorStream(true).start()
            val said = made.inputStream.bufferedReader().readText()
            check(made.waitFor() == 0) { "keytool made no certificate: $said" }
            val keys = KeyStore.getInstance("PKCS12")
            store.inputStream().use { keys.load(it, PASSWORD.toCharArray()) }
            val managers = KeyManagerFactory.getInstance(KeyManagerFactory.getDefaultAlgorithm())
            managers.init(keys, PASSWORD.toCharArray())
            return SSLContext.getInstance("TLS").apply { init(managers.keyManagers, null, null) }
        }
    }
}
