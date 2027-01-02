package com.roadwaffle.ferry.ui.viewers

import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.ui.viewers.pdf.PdfReader
import com.roadwaffle.ferry.words.Problem
import uniffi.ferry_ffi.ItemPlace

/** What a viewer is given: a file, and a way to say that it cannot be shown. */
data class Viewed(
    val ferry: Ferry,
    val locationId: Long,
    val path: String,
    /** The zip that [path] is in, when it is in one. Nothing is remembered of such a file. */
    val archive: ItemPlace? = null,
    /** The bars round it, for the file that is on screen; none for one that is only made ready beside it. */
    val chrome: ViewerChrome? = null,
    /** The slideshow it is shown in, for the file that is on screen. */
    val slides: Slides? = null,
    /** Where it says how far it has come. */
    val fetching: MutableMap<String, Fetched>? = null,
    val onOther: () -> Unit = {},
    val onProblem: (Problem) -> Unit,
)

/** What stands round the file on screen, and which document it is. */
@Stable
class ViewerChrome {
    var hidden by mutableStateOf(false)

    /** How far each file has come that is being fetched, by its path: the one beside this is made ready too. */
    val fetching = mutableStateMapOf<String, Fetched>()

    /** Whether the moving picture on screen moves; `null` when nothing there does. */
    var moves by mutableStateOf<Boolean?>(null)
    internal var pdf by mutableStateOf<PdfReader?>(null)
}

/**
 * Which files Ferry shows itself (SPEC §22.1). Adding a format means one viewer and one line here;
 * whatever is not listed opens in another app.
 */
enum class Viewer(
    vararg extensions: String,
    /** None for a text, which has a screen of its own (`EditorScreen`). */
    val content: (@Composable (Viewed, Modifier) -> Unit)? = null,
) {
    IMAGE(
        "jpg",
        "jpeg",
        "png",
        "gif",
        "webp",
        "heic",
        "heif",
        "avif",
        "bmp",
        content = { file, modifier -> ImageViewer(file, modifier) },
    ),
    PDF("pdf", content = { file, modifier -> PdfViewer(file, modifier) }),
    MEDIA(
        "mp4",
        "m4v",
        "mkv",
        "webm",
        "mov",
        "3gp",
        "mp3",
        "m4a",
        "aac",
        "flac",
        "ogg",
        "opus",
        "wav",
        content = { file, modifier -> MediaViewer(file, modifier) },
    ),

    /** A text that is a page or a picture when it is read, with its source one tap away. */
    PAGE("md", "markdown", "mdown", "html", "htm", "svg"),
    TEXT(
        "txt",
        "log",
        "csv",
        "tsv",
        "json",
        "xml",
        "yml",
        "yaml",
        "toml",
        "ini",
        "conf",
        "cfg",
        "properties",
        "sh",
        "bash",
        "zsh",
        "py",
        "rb",
        "js",
        "ts",
        "kt",
        "kts",
        "java",
        "swift",
        "rs",
        "go",
        "c",
        "h",
        "cpp",
        "hpp",
        "cs",
        "php",
        "sql",
        "css",
        "gradle",
        "srt",
        "tex",
        "gitignore",
        "syncignore",
        "vtt",
        "ics",
        "env",
        "fish",
        "jsx",
        "tsx",
        "cc",
        "m",
        "mm",
        "scss",
        "less",
        "lua",
        "pl",
        "r",
        "dart",
        "mk",
        "cmake",
        "dockerfile",
        "gitattributes",
        "lock",
        "plist",
        "xcconfig",
        "bib",
        "diff",
        "patch",
    ),
    ;

    private val extensions = extensions.toSet()

    val isText get() = this == PAGE || this == TEXT

    companion object {
        fun of(path: String): Viewer? {
            val name = path.substringAfterLast('/').lowercase()
            val extension = name.substringAfterLast('.', "")
            return if (extension.isEmpty()) {
                TEXT.takeIf { name in NAMES }
            } else {
                entries.firstOrNull {
                    extension in
                        it.extensions
                }
            }
        }

        /** Texts that are known by their whole name. */
        private val NAMES =
            setOf("dockerfile", "makefile", "readme", "license", "licence", "changelog", "authors", "copying", "todo")
    }
}
