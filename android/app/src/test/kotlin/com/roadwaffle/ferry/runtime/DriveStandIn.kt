package com.roadwaffle.ferry.runtime

import java.io.BufferedInputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.concurrent.thread

/**
 * A stand-in for Google on this computer: just the answers a sign-in and the first listing need. The core,
 * which is a debug build here, is told of it by a file in its own folder. Nothing of this has met Google.
 */
class DriveStandIn : AutoCloseable {
    private val socket = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
    val address = "http://127.0.0.1:${socket.localPort}"
    val asked = CopyOnWriteArrayList<String>()

    /** What the next exchange of a code or a listing answers with instead: its status and its text. */
    @Volatile var token: Pair<Int, String>? = null

    @Volatile var files: Pair<Int, String>? = null

    init {
        thread(isDaemon = true) {
            while (!socket.isClosed) {
                val client = runCatching { socket.accept() }.getOrNull() ?: break
                runCatching {
                    client.use {
                        val input = BufferedInputStream(it.getInputStream())
                        val head = StringBuilder()
                        while (!head.endsWith("\r\n\r\n")) {
                            val next = input.read()
                            if (next < 0) return@use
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
                        val (status, body) = answer(line.split(' ')[1])
                        val bytes = body.toByteArray()
                        it.getOutputStream().write(
                            (
                                "HTTP/1.1 $status X\r\nContent-Type: application/json\r\n" +
                                    "Content-Length: ${bytes.size}\r\nConnection: close\r\n\r\n"
                            ).toByteArray() + bytes,
                        )
                    }
                }
            }
        }
    }

    private fun answer(path: String): Pair<Int, String> =
        when {
            path.startsWith("/token") -> {
                token ?: (
                    200 to """{"access_token":"made-up-access","expires_in":3600,"refresh_token":"made-up-refresh",
                        "scope":"https://www.googleapis.com/auth/drive","token_type":"Bearer"}"""
                )
            }

            path.startsWith("/drive/v3/about") -> {
                200 to
                    """{"user":{"emailAddress":"someone@example.com"},"storageQuota":{"limit":"1000","usage":"10"}}"""
            }

            path.startsWith("/drive/v3/files/root") -> {
                200 to """{"id":"root-id"}"""
            }

            path.startsWith("/drive/v3/files") -> {
                files ?: (
                    200 to """{"files":[{"id":"doc-1","name":"Trip","parents":["root-id"],
                        "mimeType":"application/vnd.google-apps.document"}]}"""
                )
            }

            else -> {
                200 to "{}"
            }
        }

    override fun close() = socket.close()
}
