package com.roadwaffle.ferry.ui.settings

import android.content.res.AssetManager
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.wide.readable
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

/** What `scripts/android/notices.sh` writes: the work of others in the app, and each licence text once. */
@Serializable
data class Acknowledgements(
    val format: Int,
    val crates: List<Library>,
    val texts: List<Licence>,
) {
    @Serializable
    data class Library(
        val name: String,
        val version: String,
        val licence: String,
        val source: String,
        val texts: List<Int>,
    ) {
        val title get() = "$name $version".trim()
    }

    @Serializable
    data class Licence(
        val licence: String,
        val name: String,
        val text: String,
    )

    /** The texts of one library, in paragraphs: one long text would be laid out whole. */
    fun paragraphs(title: String): List<String> =
        crates
            .first { it.title == title }
            .texts
            .flatMap { texts[it].text.split(BLANK) }
            .filter(String::isNotBlank)

    companion object {
        const val LIBRARIES = "libraries.json"
        const val CORE = "core.json"
        private val BLANK = Regex("\n\\s*\n")

        fun read(text: String): Acknowledgements = Json.decodeFromString(text)

        suspend fun load(
            assets: AssetManager,
            list: String,
        ): Acknowledgements =
            withContext(Dispatchers.IO) { read(assets.open("notices/$list").use { it.readBytes().decodeToString() }) }
    }
}

/** Everything Ferry is built with. A row opens its licence. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AcknowledgementsScreen(
    onBack: () -> Unit,
    onOpen: (list: String, title: String) -> Unit,
) {
    val assets = LocalContext.current.assets
    val lists by produceState<List<Pair<String, Acknowledgements>>?>(null) {
        value =
            listOf(Acknowledgements.LIBRARIES, Acknowledgements.CORE).map { it to Acknowledgements.load(assets, it) }
    }
    Scaffold(topBar = {
        TopAppBar(
            title = { Text(stringResource(R.string.licences_title)) },
            navigationIcon = { BackButton(onBack) },
        )
    }) { padding ->
        val shown = lists ?: return@Scaffold Waiting(Modifier.padding(padding))
        LazyColumn(Modifier.padding(padding), contentPadding = readable()) {
            item { Note(stringResource(R.string.licences_note)) }
            shown.forEach { (list, all) ->
                item {
                    SectionTitle(
                        if (list == Acknowledgements.CORE) R.string.licences_core else R.string.licences_app,
                    )
                }
                items(all.crates, key = { "$list ${it.title}" }) { library ->
                    Row(
                        title = library.title,
                        icon = R.drawable.ic_info,
                        detail = library.licence,
                        onClick = { onOpen(list, library.title) },
                    )
                }
            }
        }
    }
}

/** One library: where its source is, which MPL-2.0 asks to be said, and its licence. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun LicenceScreen(
    list: String,
    title: String,
    onBack: () -> Unit,
) {
    val assets = LocalContext.current.assets
    val all by produceState<Acknowledgements?>(null) { value = Acknowledgements.load(assets, list) }
    Scaffold(topBar = {
        TopAppBar(title = { Text(title) }, navigationIcon = { BackButton(onBack) })
    }) { padding ->
        val shown = all ?: return@Scaffold Waiting(Modifier.padding(padding))
        val source = shown.crates.first { it.title == title }.source
        val paragraphs = listOf(stringResource(R.string.licences_source, source)) + shown.paragraphs(title)
        SelectionContainer(Modifier.padding(padding)) {
            LazyColumn {
                items(paragraphs) {
                    Text(
                        it,
                        Modifier.padding(horizontal = 16.dp, vertical = 6.dp),
                        MaterialTheme.colorScheme.onSurface,
                        style = MaterialTheme.typography.bodyMedium,
                    )
                }
            }
        }
    }
}
