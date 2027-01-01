package com.roadwaffle.ferry.ui.viewers.pdf.words

/**
 * The language a page is in, for the voice that reads it. Told by its letters and its smallest words, here and not by a
 * service of the phone's, since the words may come from a vault.
 */
internal object Language {
    private val words =
        mapOf(
            "en" to "the and of to in is that it was for with as on be at by this not are from",
            "de" to "der die und das ist nicht ein eine zu den mit sich auf für von dem im auch es werden",
            "fr" to "le la les et des est une du dans que qui pas pour sur au avec ce il sont par",
            "es" to "el la los las y es una que en por con para del se no su al lo como más",
            "pt" to "o os as e é uma que em por com para do da não se no na um ao mais",
            "it" to "il la di che e è un una per non con del della sono nel le i si da gli",
            "nl" to "de het een en van is dat niet op te zijn met voor aan er ook als bij door naar",
            "sv" to "och att det som en är på av för med inte den till har de ett om var jag från",
            "da" to "og at det som en er på af for med ikke den til har de et om var jeg fra",
            "nb" to "og å det som en er på av for med ikke den til har de et om var jeg fra",
            "fi" to "ja on ei se että oli hän mutta ovat niin kuin myös joka tai sen ole mitä kun",
            "pl" to "i w nie na się z do to że jest o jak po co od za przez ale są dla",
            "cs" to "a je se na že v to s z do o i jako za by po ale nebo jsou pro",
            "tr" to "ve bir bu da de için ile çok ne gibi daha o ama olarak var kadar sonra olan en ki",
            "hu" to "a az és hogy nem is egy ez de van meg csak volt mint el már ha vagy azt még",
            "ro" to "și în de la a cu nu o un pe că este din care mai pentru sunt ce se ca",
            "id" to
                "yang dan di itu dengan untuk tidak ini dari dalam akan pada juga saya ke karena ada mereka oleh kami",
            "vi" to "và của là không có được cho một trong người với các này đã những để khi đến cũng tôi",
        ).mapValues { it.value.split(' ').toSet() }

    private val letters =
        listOf(
            "he" to '\u0590'..'\u05FF',
            "ar" to '\u0600'..'\u06FF',
            "ja" to '\u3040'..'\u30FF',
            "ko" to '\uAC00'..'\uD7AF',
            "el" to '\u0370'..'\u03FF',
            "hi" to '\u0900'..'\u097F',
            "th" to '\u0E00'..'\u0E7F',
            "hy" to '\u0530'..'\u058F',
            "ka" to '\u10A0'..'\u10FF',
            "bn" to '\u0980'..'\u09FF',
            "ta" to '\u0B80'..'\u0BFF',
            "te" to '\u0C00'..'\u0C7F',
        )

    /** Null where it cannot be told. */
    fun of(text: String): String? {
        val sample = text.take(SAMPLE)
        val all = sample.count(Char::isLetter)
        if (all < LEAST_LETTERS) return null
        // Japanese has Chinese letters too, and no Chinese text has Japanese ones.
        letters
            .firstOrNull { (name, range) ->
                sample.count { it in range } * (
                    if (name ==
                        "ja"
                    ) {
                        6
                    } else {
                        2
                    }
                ) > all
            }?.let {
                return if (it.first == "ar" && sample.any { char -> char in "پچژگ" }) "fa" else it.first
            }
        if (sample.count { it in '\u4E00'..'\u9FFF' } * 2 > all) return "zh"
        if (sample.count { it in '\u0400'..'\u04FF' } * 2 > all) {
            return if (sample.any { it in "іїєґІЇЄҐ" }) "uk" else "ru"
        }
        val said = Regex("\\p{L}+").findAll(sample.lowercase()).map { it.value }.toList()
        if (said.size < LEAST_WORDS) return null
        val (first, second) =
            words.map { (name, small) -> name to said.count { it in small } }.sortedByDescending { it.second }.take(2)
        // Norwegian and Danish are told apart by one word or two, and either voice reads the other.
        val isClear = first.second > second.second || setOf(first.first, second.first) == setOf("da", "nb")
        return first.first.takeIf { isClear && first.second * LEAST_SHARE >= said.size }
    }

    private const val SAMPLE = 3000
    private const val LEAST_LETTERS = 12
    private const val LEAST_WORDS = 6
    private const val LEAST_SHARE = 9
}
