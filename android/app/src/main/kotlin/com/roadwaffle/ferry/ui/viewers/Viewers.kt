package com.roadwaffle.ferry.ui.viewers

import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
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
    val onOther: () -> Unit = {},
    val onProblem: (Problem) -> Unit,
)

/** What stands round the file on screen, and which document it is. */
@Stable
class ViewerChrome {
    var hidden by mutableStateOf(false)
    internal var pdf by mutableStateOf<PdfReader?>(null)
}

/**
 * Which files Ferry shows itself (SPEC §22.1). Adding a format means one viewer and one line here;
 * whatever is not listed opens in another app.
 */
enum class Viewer(
    vararg extensions: String,
    val content: @Composable (Viewed, Modifier) -> Unit,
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
    PAGE("md", "markdown", "html", "htm", content = { file, modifier -> PageViewer(file, modifier) }),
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
        content = { file, modifier -> TextViewer(file, modifier) },
    ),
    ;

    private val extensions = extensions.toSet()

    companion object {
        fun of(path: String): Viewer? {
            val extension = path.substringAfterLast('/').substringAfterLast('.', "").lowercase()
            return entries.firstOrNull { extension in it.extensions }
        }
    }
}
