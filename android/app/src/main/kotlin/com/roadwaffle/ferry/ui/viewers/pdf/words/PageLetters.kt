package com.roadwaffle.ferry.ui.viewers.pdf.words

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size

/**
 * What Android's renderer says of a page's words: one text for all of the page, whose lines end in CR and LF, and
 * where each letter stands, in points from the top left of the page as it is shown.
 */
internal class PageLetters(
    val text: String,
    val size: Size,
) {
    private val boxes = arrayOfNulls<Rect>(text.length)
    private val feet = arrayOfNulls<Offset>(text.length)

    /** [foot] is where the letter begins on the line it stands on. */
    fun put(
        index: Int,
        box: Rect,
        foot: Offset,
    ) {
        boxes[index] = box
        feet[index] = foot
    }

    /** None for a space or the end of a line. */
    fun box(index: Int): Rect? = boxes[index]

    fun foot(index: Int): Offset? = feet[index]
}

/**
 * Which number a letter of the text has where the renderer is asked for its place.
 *
 * The two are not counted alike: after a word that is parted at the end of a line, each letter is asked for under a
 * number that is two lower, and after two such words four lower (SPEC §27, 2027-01-01). The renderer says which
 * letter it found, and that is believed before any rule: where it is another one, the next that fit are looked for.
 */
internal class LetterPlaces(
    private val text: String,
    /** The letter that the renderer has under a number. */
    private val said: (Int) -> String?,
) {
    private var apart = 0

    /** To be asked for each letter in turn. */
    fun of(index: Int): Int {
        if (!fits(index, apart)) {
            (1..FAR)
                .asSequence()
                .flatMap { sequenceOf(apart - it, apart + it) }
                .firstOrNull { fits(index, it) && fitsOn(index, it) }
                ?.let { apart = it }
        }
        return index + apart
    }

    private fun fits(
        index: Int,
        apart: Int,
    ) = said(index + apart)?.contains(text[index]) == true

    /** One letter that is the same says little: those after it must be too. */
    private fun fitsOn(
        index: Int,
        apart: Int,
    ) = (index + 1..text.lastIndex)
        .asSequence()
        .filterNot { text[it].isWhitespace() }
        .take(SURE)
        .all { fits(it, apart) }

    private companion object {
        /** A few line ends at once, such as those of a narrow column. */
        const val FAR = 8
        const val SURE = 4
    }
}

/** How the words of a page stand on it: a table printed along the long side is read with the head to the side. */
internal enum class Turn {
    NONE,
    UPWARDS,
    DOWNWARDS,
    ;

    /** As the page is when its words lie. */
    fun lay(
        at: Offset,
        page: Size,
    ) = when (this) {
        NONE -> at
        UPWARDS -> Offset(page.height - at.y, at.x)
        DOWNWARDS -> Offset(at.y, page.width - at.x)
    }

    /** As the page is shown. */
    fun back(
        at: Offset,
        page: Size,
    ) = when (this) {
        NONE -> at
        UPWARDS -> Offset(at.y, page.height - at.x)
        DOWNWARDS -> Offset(page.width - at.y, at.x)
    }

    fun lay(
        box: Rect,
        page: Size,
    ) = between(lay(box.topLeft, page), lay(box.bottomRight, page))

    fun back(
        box: Rect,
        page: Size,
    ) = between(back(box.topLeft, page), back(box.bottomRight, page))

    fun size(page: Size) = if (this == NONE) page else Size(page.height, page.width)

    private fun between(
        one: Offset,
        other: Offset,
    ) = Rect(minOf(one.x, other.x), minOf(one.y, other.y), maxOf(one.x, other.x), maxOf(one.y, other.y))
}
