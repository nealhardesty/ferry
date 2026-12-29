package com.roadwaffle.ferry.runtime

/**
 * A Google OAuth client ID, recognised wherever it turns up (SPEC §8.5,
 * D-10): typed, pasted among other text, in a file Google offers, or in a
 * `ferry://google-client?id=…` link. Recognising one says nothing about
 * whether Google will accept it: only the sign-in does.
 *
 * It is not a password, but it is the person's own: it is never logged and
 * is shown masked. So this prints as nothing.
 */
class GoogleClientId private constructor(
    /** The number of the Google Cloud project the client belongs to. */
    val projectNumber: String,
    private val key: String,
) {
    /** The whole ID, as Google's sign-in wants it. */
    val value: String get() = "$projectNumber-$key$SUFFIX"

    /** The project number whole, which tells two clients apart, and of the rest only its ends. */
    val masked: String
        get() {
            val shown = if (key.length > SHOWN) "${key.take(END)}…${key.takeLast(END)}" else "…"
            return "$projectNumber-$shown$SUFFIX"
        }

    override fun equals(other: Any?) = other is GoogleClientId && other.value == value

    override fun hashCode() = value.hashCode()

    override fun toString() = "GoogleClientId"

    companion object {
        const val SUFFIX = ".apps.googleusercontent.com"
        const val LINK = "ferry://google-client"

        /** Nothing Google offers is near this size; a larger file is not read. */
        const val LARGEST_FILE = 256 * 1024

        private const val SHOWN = 8
        private const val END = 4
        private val plain = Regex("""([0-9]{6,})-([a-z0-9_]{8,})\.apps\.googleusercontent\.com""")
        private val backwards = Regex("""com\.googleusercontent\.apps\.[0-9]{6,}-[a-z0-9_]{8,}""")

        /** The first client ID anywhere in a text. */
        fun find(text: String): GoogleClientId? =
            plain.find(text.lowercase())?.let { GoogleClientId(it.groupValues[1], it.groupValues[2]) }

        /**
         * What a text or a file holds. The same characters make every kind of
         * client ID, but what comes with one often says what it is for: only an
         * iPhone's client has an "iOS URL scheme", and only a Desktop or Web
         * client has a secret. Those are known not to work here, so they are not taken.
         */
        fun read(text: String): Read {
            val small = text.lowercase()
            val found = find(small)
            return when {
                backwards.containsMatchIn(small) || "<key>bundle_id</key>" in small -> Read.ForIPhone
                found == null -> Read.Nothing
                "\"client_secret\"" in small || "\"web\"" in small -> Read.OtherKind
                else -> Read.Found(found)
            }
        }

        /** Whether a shared file is about a client and nothing else, and not a note that happens to mention one. */
        fun isClientFile(text: String): Boolean {
            val start = text.trimStart()
            val formed = start.startsWith("{") || start.startsWith("<?xml") || start.startsWith("<plist")
            return if (formed) {
                "client_id" in text.lowercase() && read(text) != Read.Nothing
            } else {
                text.trim().lowercase() == find(text)?.value
            }
        }
    }

    sealed interface Read {
        data class Found(
            val id: GoogleClientId,
        ) : Read

        data object ForIPhone : Read

        data object OtherKind : Read

        data object Nothing : Read
    }
}
