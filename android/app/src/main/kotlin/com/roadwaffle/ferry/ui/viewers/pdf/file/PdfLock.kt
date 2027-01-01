package com.roadwaffle.ferry.ui.viewers.pdf.file

import java.io.InputStream
import java.security.MessageDigest
import java.text.Normalizer
import javax.crypto.Cipher
import javax.crypto.spec.IvParameterSpec
import javax.crypto.spec.SecretKeySpec

/** Opens the strings and streams of a document with a password (ISO 32000-2, 7.6: the standard handler). */
internal class PdfLock private constructor(
    private val key: ByteArray,
    /** Whether it was opened as its author, who may do everything. */
    private val isOwner: Boolean,
    private val facts: Facts,
) {
    enum class Way { NONE, RC4, AES_128, AES_256 }

    private class Facts(
        val version: Int,
        val revision: Int,
        val length: Int,
        val owner: ByteArray,
        val user: ByteArray,
        val ownerKey: ByteArray,
        val userKey: ByteArray,
        val permissions: Int,
        val locksMetadata: Boolean,
        val id: ByteArray,
        val ways: Map<String, Way>,
        val strings: Way,
        val streams: Way,
    )

    val rights: PdfRights =
        if (isOwner) {
            PdfRights.ALL
        } else {
            val may = { bit: Int -> facts.permissions shr (bit - 1) and 1 == 1 }
            // The oldest handler has one word for every change.
            PdfRights(copy = may(5), print = may(3), assemble = may(if (facts.revision >= 3) 11 else 4))
        }

    fun string(
        bytes: ByteArray,
        number: Int,
        generation: Int,
    ): ByteArray {
        if (facts.strings == Way.NONE) return bytes
        return open(bytes.inputStream(), facts.strings, number, generation).use(InputStream::readBytes)
    }

    /** [named] is the way the stream itself names, in place of the document's. */
    fun stream(
        from: InputStream,
        stream: PdfStream,
        named: String?,
    ): InputStream {
        val way =
            when {
                named != null -> facts.ways[named] ?: Way.NONE
                !facts.locksMetadata && stream.facts["Type"].asName() == "Metadata" -> Way.NONE
                else -> facts.streams
            }
        return open(from, way, stream.number, stream.generation)
    }

    private fun open(
        from: InputStream,
        way: Way,
        number: Int,
        generation: Int,
    ): InputStream =
        when (way) {
            Way.NONE -> from
            Way.RC4 -> Rc4Input(from, objectKey(number, generation, aes = false))
            Way.AES_128 -> AesInput(from, objectKey(number, generation, aes = true))
            Way.AES_256 -> AesInput(from, key)
        }

    private fun objectKey(
        number: Int,
        generation: Int,
        aes: Boolean,
    ): ByteArray {
        val more =
            byteArrayOf(
                number.toByte(),
                (number shr 8).toByte(),
                (number shr 16).toByte(),
                generation.toByte(),
                (
                    generation shr
                        8
                ).toByte(),
            )
        return md5(key, more, if (aes) SALT else ByteArray(0)).copyOf(minOf(key.size + 5, 16))
    }

    companion object {
        private val SALT = "sAlT".toByteArray()
        private val PAD =
            intArrayOf(
                0x28,
                0xBF,
                0x4E,
                0x5E,
                0x4E,
                0x75,
                0x8A,
                0x41,
                0x64,
                0x00,
                0x4E,
                0x56,
                0xFF,
                0xFA,
                0x01,
                0x08,
                0x2E,
                0x2E,
                0x00,
                0xB6,
                0xD0,
                0x68,
                0x3E,
                0x80,
                0x2F,
                0x0C,
                0xA9,
                0xFE,
                0x64,
                0x53,
                0x69,
                0x7A,
            ).let { all -> ByteArray(32) { all[it].toByte() } }

        /** @throws PdfFault when neither the password nor none at all opens it. */
        fun open(
            facts: Map<*, *>,
            id: ByteArray,
            password: String?,
            get: (Any?) -> Any?,
        ): PdfLock {
            if (get(facts["Filter"]).asName() != "Standard") fault("locked by something else")
            val read = read(facts, id, get)
            for (one in listOfNotNull(password, "").distinct()) {
                for (bytes in spellings(one, read.revision)) {
                    // As the author first, who may do more.
                    if (bytes.isNotEmpty()) asOwner(read, bytes)?.let { return PdfLock(it, true, read) }
                    asUser(read, bytes)?.let { return PdfLock(it, false, read) }
                }
            }
            fault("not its password")
        }

        private fun read(
            facts: Map<*, *>,
            id: ByteArray,
            get: (Any?) -> Any?,
        ): Facts {
            fun text(key: String) = (get(facts[key]) as? PdfText)?.bytes ?: ByteArray(0)
            val version = get(facts["V"]).asInt() ?: 0
            val revision = get(facts["R"]).asInt() ?: 2
            if (version !in setOf(1, 2, 4, 5) || revision !in 2..6) fault("a lock that is not known")
            val ways = mutableMapOf("Identity" to Way.NONE)
            (get(facts["CF"]) as? Map<*, *>)?.forEach { (name, one) ->
                ways[name as String] =
                    when (get((get(one) as? Map<*, *>)?.get("CFM")).asName()) {
                        "V2" -> Way.RC4
                        "AESV2" -> Way.AES_128
                        "AESV3" -> Way.AES_256
                        else -> Way.NONE
                    }
            }

            fun way(key: String) =
                if (version <
                    4
                ) {
                    Way.RC4
                } else {
                    ways[get(facts[key]).asName() ?: "Identity"] ?: Way.NONE
                }
            val bits = get(facts["Length"]).asInt() ?: 40
            val length =
                when (version) {
                    1 -> 5

                    // Some say it in bytes.
                    2 -> (if (bits < 40) bits else bits / 8).coerceIn(5, 16)

                    4 -> 16

                    else -> 32
                }
            return Facts(
                version,
                revision,
                length,
                text("O"),
                text("U"),
                text("OE"),
                text("UE"),
                // Some write it without its sign.
                (get(facts["P"]).asLong() ?: 0).toInt(),
                get(facts["EncryptMetadata"]) != false,
                id,
                ways,
                way("StrF"),
                way("StmF"),
            )
        }

        /** A password as bytes: it is not said anywhere which letters its author's app knew. */
        private fun spellings(
            password: String,
            revision: Int,
        ): List<ByteArray> {
            val plain = password.toByteArray()
            val all =
                if (revision >= 5) {
                    val prepared = Normalizer.normalize(password, Normalizer.Form.NFKC).toByteArray()
                    listOf(prepared, plain).map { it.copyOf(minOf(it.size, 127)) }
                } else {
                    listOfNotNull(pdfBytes(password), plain)
                }
            return all.distinctBy { it.toList() }
        }

        private fun asUser(
            facts: Facts,
            password: ByteArray,
        ): ByteArray? {
            if (facts.revision >= 5) return newKey(facts, password, facts.user, facts.userKey, ByteArray(0))
            val key = oldKey(facts, password)
            val (proof, size) =
                if (facts.revision == 2) {
                    rc4(key, PAD) to 32
                } else {
                    (0..19).fold(md5(PAD, facts.id)) { text, turn -> rc4(turned(key, turn), text) } to 16
                }
            return key.takeIf { facts.user.size >= size && proof.copyOf(size).contentEquals(facts.user.copyOf(size)) }
        }

        private fun asOwner(
            facts: Facts,
            password: ByteArray,
        ): ByteArray? {
            if (facts.revision >= 5) {
                if (facts.user.size < 48) return null
                return newKey(facts, password, facts.owner, facts.ownerKey, facts.user.copyOf(48))
            }
            if (facts.owner.size < 32) return null
            var hash = md5(padded(password))
            if (facts.revision >= 3) repeat(50) { hash = md5(hash) }
            val key = hash.copyOf(facts.length)
            val turns = if (facts.revision == 2) 0..0 else 0..19
            val user = turns.reversed().fold(facts.owner.copyOf(32)) { text, turn -> rc4(turned(key, turn), text) }
            return asUser(facts, user)
        }

        /** Algorithm 2. */
        private fun oldKey(
            facts: Facts,
            password: ByteArray,
        ): ByteArray {
            val p = facts.permissions
            val may = byteArrayOf(p.toByte(), (p shr 8).toByte(), (p shr 16).toByte(), (p shr 24).toByte())
            val open = if (facts.revision >= 4 && !facts.locksMetadata) ByteArray(4) { -1 } else ByteArray(0)
            var hash = md5(padded(password), facts.owner.copyOf(32), may, facts.id, open)
            if (facts.revision >= 3) repeat(50) { hash = md5(hash.copyOf(facts.length)) }
            return hash.copyOf(facts.length)
        }

        /** Algorithm 2.A. [proof] is a hash of 32 bytes, 8 to check the password with and 8 to open the key with. */
        private fun newKey(
            facts: Facts,
            password: ByteArray,
            proof: ByteArray,
            wrapped: ByteArray,
            user: ByteArray,
        ): ByteArray? {
            if (proof.size < 48 || wrapped.size < 32) return null

            fun hash(salt: ByteArray) =
                if (facts.revision == 5) sha(256, password, salt, user) else slowHash(password, salt, user)
            if (!hash(proof.copyOfRange(32, 40)).contentEquals(proof.copyOf(32))) return null
            val cipher = Cipher.getInstance("AES/CBC/NoPadding")
            cipher.init(
                Cipher.DECRYPT_MODE,
                SecretKeySpec(hash(proof.copyOfRange(40, 48)), "AES"),
                IvParameterSpec(ByteArray(16)),
            )
            return cipher.doFinal(wrapped, 0, 32)
        }

        /** Algorithm 2.B. */
        private fun slowHash(
            password: ByteArray,
            salt: ByteArray,
            user: ByteArray,
        ): ByteArray {
            var key = sha(256, password, salt, user)
            var round = 0
            while (true) {
                val one = password + key + user
                val all = ByteArray(one.size * 64) { one[it % one.size] }
                val cipher = Cipher.getInstance("AES/CBC/NoPadding")
                cipher.init(
                    Cipher.ENCRYPT_MODE,
                    SecretKeySpec(key.copyOf(16), "AES"),
                    IvParameterSpec(key.copyOfRange(16, 32)),
                )
                val locked = cipher.doFinal(all)
                // The first 16 bytes as one number, modulo 3: 256 is 1 modulo 3.
                val kind = (0 until 16).sumOf { locked[it].toInt() and 0xFF } % 3
                key = sha(listOf(256, 384, 512)[kind], locked)
                round++
                if (round >= 64 && (locked.last().toInt() and 0xFF) <= round - 32) return key.copyOf(32)
            }
        }

        private fun padded(password: ByteArray) = (password + PAD).copyOf(32)

        private fun turned(
            key: ByteArray,
            turn: Int,
        ) = ByteArray(key.size) { (key[it].toInt() xor turn).toByte() }

        private fun hash(
            name: String,
            parts: Array<out ByteArray>,
        ): ByteArray = MessageDigest.getInstance(name).also { parts.forEach(it::update) }.digest()

        private fun md5(vararg parts: ByteArray) = hash("MD5", parts)

        private fun sha(
            size: Int,
            vararg parts: ByteArray,
        ) = hash("SHA-$size", parts)

        private fun rc4(
            key: ByteArray,
            text: ByteArray,
        ) = Rc4Input(text.inputStream(), key).readBytes()
    }
}

/** RC4 by hand: not every Android still has it with a key as short as these. */
private class Rc4Input(
    private val from: InputStream,
    key: ByteArray,
) : InputStream() {
    private val box = IntArray(256) { it }
    private var one = 0
    private var two = 0

    init {
        var other = 0
        for (at in 0 until 256) {
            other = other + box[at] + (key[at % key.size].toInt() and 0xFF) and 0xFF
            swap(at, other)
        }
    }

    private fun swap(
        left: Int,
        right: Int,
    ) {
        val held = box[left]
        box[left] = box[right]
        box[right] = held
    }

    private fun turn(byte: Int): Int {
        one = one + 1 and 0xFF
        two = two + box[one] and 0xFF
        swap(one, two)
        return byte and 0xFF xor box[box[one] + box[two] and 0xFF]
    }

    override fun read(): Int = from.read().let { if (it < 0) it else turn(it) }

    override fun read(
        into: ByteArray,
        start: Int,
        count: Int,
    ): Int {
        val got = from.read(into, start, count)
        for (at in start until start + got) into[at] = turn(into[at].toInt()).toByte()
        return got
    }
}

/** AES with the first block as its beginning. What is left over at the end, and a wrong filling, are borne. */
private class AesInput(
    private val from: InputStream,
    private val key: ByteArray,
) : PieceInput() {
    private val cipher = Cipher.getInstance("AES/CBC/NoPadding")
    private var ahead: ByteArray? = null
    private var begun = false

    private fun block(): ByteArray? {
        val locked = ByteArray(BLOCK)
        val count = from.fillUp(locked) / 16 * 16
        return if (count == 0) null else cipher.update(locked, 0, count)
    }

    override fun fill(): Boolean {
        if (!begun) {
            begun = true
            val first = ByteArray(16)
            if (from.fillUp(first) < 16) return false
            cipher.init(Cipher.DECRYPT_MODE, SecretKeySpec(key, "AES"), IvParameterSpec(first))
            ahead = block()
        }
        val now = ahead ?: return false
        ahead = block()
        piece = now
        end = now.size
        if (ahead == null && end > 0) {
            val filling = now.last().toInt()
            if (filling in 1..16 && (1..filling).all { now[end - it].toInt() == filling }) end -= filling
        }
        return true
    }

    private companion object {
        const val BLOCK = 16 * 1024
    }
}
