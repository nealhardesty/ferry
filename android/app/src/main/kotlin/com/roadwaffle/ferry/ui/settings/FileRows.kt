package com.roadwaffle.ferry.ui.settings

import android.content.Context
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.syncs.OneOf
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.bytes
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.launch

/**
 * A setting with a few answers, each as the core keeps it: a number, a word in quotes, or `null` (SPEC §18).
 */
private enum class FileSetting(
    val key: String,
    @StringRes val title: Int,
    @DrawableRes val icon: Int,
    val answers: List<String>,
) {
    ON_WIFI("transfers.at_once_wifi", R.string.transfers_wifi, R.drawable.ic_wifi, (1..8).map { "$it" }),
    ON_MOBILE("transfers.at_once_mobile", R.string.transfers_mobile, R.drawable.ic_smartphone, (1..4).map { "$it" }),
    ASK_ABOVE(
        "transfers.ask_above_on_mobile",
        R.string.transfers_ask,
        R.drawable.ic_warning,
        listOf("null") + mebibytes(50, 100, 500, 1024),
    ),
    REMOTE(
        "thumbnails.remote",
        R.string.thumbnails_remote,
        R.drawable.ic_image,
        listOf("\"wifi\"", "\"always\"", "\"never\""),
    ),
    ROOM("thumbnails.cache_bytes", R.string.thumbnails_room, R.drawable.ic_image, mebibytes(100, 250, 500, 1024, 2048)),
    ;

    fun words(
        context: Context,
        answer: String,
    ): String =
        when (this) {
            ON_WIFI, ON_MOBILE -> {
                answer
            }

            ASK_ABOVE -> {
                answer.toULongOrNull()?.let { context.getString(R.string.transfers_ask_above, bytes(context, it)) }
                    ?: context.getString(R.string.transfers_ask_never)
            }

            REMOTE -> {
                context.getString(
                    when (answer.trim('"')) {
                        "always" -> R.string.thumbnails_always
                        "never" -> R.string.thumbnails_never
                        else -> R.string.thumbnails_wifi
                    },
                )
            }

            ROOM -> {
                answer.toULongOrNull()?.let { bytes(context, it) }.orEmpty()
            }
        }
}

private fun mebibytes(vararg sizes: Long) = sizes.map { "${it * 1024 * 1024}" }

/** Copies and moves, and the small pictures of files. */
@Composable
internal fun FileRows(
    ferry: Ferry,
    onProblem: (Problem) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var now by remember { mutableStateOf<Map<String, String>>(emptyMap()) }
    var asks by remember { mutableStateOf<FileSetting?>(null) }
    LaunchedEffect(Unit) { quietly { now = ferry.core.settings().associate { it.key to it.valueJson } } }

    @Composable
    fun Setting(setting: FileSetting) =
        Row(
            title = stringResource(setting.title),
            icon = setting.icon,
            detail = now[setting.key]?.let { setting.words(context, it) }.orEmpty(),
            onClick = { asks = setting },
        )
    SectionTitle(R.string.transfers_at_once)
    Setting(FileSetting.ON_WIFI)
    Setting(FileSetting.ON_MOBILE)
    Setting(FileSetting.ASK_ABOVE)
    Note(stringResource(R.string.transfers_note))
    SectionTitle(R.string.thumbnails_title)
    Setting(FileSetting.REMOTE)
    Setting(FileSetting.ROOM)
    Note(stringResource(R.string.thumbnails_note))
    asks?.let { setting ->
        val answers = setting.answers.map { it to setting.words(context, it) }
        OneOf(setting.title, answers, now[setting.key], { asks = null }) { answer ->
            scope.launch {
                runCatching { ferry.core.setSettingJson(setting.key, answer) }
                    .onSuccess { now = now + (setting.key to answer) }
                    .onFailure { onProblem(it.problem()) }
            }
        }
    }
}
