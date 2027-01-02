package com.roadwaffle.ferry.ui.viewers.pdf

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.os.PersistableBundle
import android.widget.Toast
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import androidx.core.content.FileProvider
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.TooManyPages
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.Sheet
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.viewers.Viewed
import com.roadwaffle.ferry.ui.viewers.pdf.file.PdfFile
import com.roadwaffle.ferry.ui.wide.Place
import com.roadwaffle.ferry.ui.wide.nameOf
import com.roadwaffle.ferry.ui.wide.otherFolder
import com.roadwaffle.ferry.ui.wide.takesFiles
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.lastName
import com.roadwaffle.ferry.words.parentPath
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.IOException

/** Save, print or copy some of the pages (SPEC §22.10). The document itself is not changed. */
@Composable
internal fun PdfTakePages(
    reader: PdfReader,
    file: Viewed,
    onDismiss: () -> Unit,
) {
    val inside = reader.inside ?: return
    // Of the screen, not of the sheet: the system prints only for an activity.
    val context = LocalContext.current
    val taking = remember(reader, inside) { PdfTaking(reader, inside, file) }
    val places by file.ferry.places.state
        .collectAsStateWithLifecycle()
    val here = Place.Folder(file.locationId, parentPath(file.path)).takeIf { file.archive == null }
    val other = otherFolder()?.takeIf { it != here && places.takesFiles(it) }
    DisposableEffect(taking) { onDispose { taking.isShown = false } }
    // A place that cannot be written to is not offered.
    val canHere by produceState(false, here) { value = here != null && file.canWrite(here) }
    val canOther by produceState(false, other) { value = other != null && file.canWrite(other) }
    Sheet(onDismiss) {
        Column(
            Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 24.dp).padding(bottom = 24.dp),
            Arrangement.spacedBy(12.dp),
        ) {
            Text(
                stringResource(R.string.pdf_take),
                Modifier.semantics { heading() },
                style = MaterialTheme.typography.titleLarge,
            )
            Numbers(taking, reader.count)
            val targets = listOfNotNull(here.takeIf { canHere }, other.takeIf { canOther })
            if (taking.canSave && targets.isNotEmpty()) {
                Saving(
                    taking,
                    targets,
                    { it == here },
                    { places.nameOf(it) },
                    reader.askedForPassword,
                ) { taking.save(context, it) }
            }
            val printer = remember(context) { context.packageManager.hasSystemFeature(PackageManager.FEATURE_PRINTING) }
            if (inside.rights.print && printer) {
                OutlinedButton(
                    { taking.print(context) },
                    Modifier.fillMaxWidth().testTag("pdf-take-print"),
                    enabled = taking.pages != null && !taking.isWorking,
                ) { Text(stringResource(R.string.pdf_take_print)) }
            }
            if (inside.rights.copy) {
                OutlinedButton(
                    { taking.copy(context) },
                    Modifier.fillMaxWidth().testTag("pdf-take-copy"),
                    enabled = taking.pages?.size == 1 && !taking.isWorking,
                ) {
                    Text(
                        stringResource(if (taking.isCopied) R.string.pdf_take_copied else R.string.pdf_take_copy),
                        Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                    )
                }
            }
            if (!taking.canSave || !inside.rights.print ||
                !inside.rights.copy
            ) {
                Small(stringResource(R.string.pdf_take_not_all))
            }
        }
    }
}

@Composable
private fun Numbers(
    taking: PdfTaking,
    count: Int,
) {
    var typed by remember { mutableStateOf(TextFieldValue(taking.numbers)) }
    OutlinedTextField(
        typed,
        {
            typed = it
            taking.type(it.text)
        },
        Modifier
            .fillMaxWidth()
            // What is typed takes the place of what is there.
            .onFocusChanged { if (it.isFocused) typed = typed.copy(selection = TextRange(0, typed.text.length)) }
            .testTag("pdf-take-pages"),
        label = { Text(stringResource(R.string.pdf_pages)) },
        isError = taking.pages == null,
        supportingText = { Text(stringResource(R.string.pdf_take_range, count)) },
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Done),
        singleLine = true,
    )
}

@Composable
private fun Saving(
    taking: PdfTaking,
    targets: List<Place.Folder>,
    isHere: (Place.Folder) -> Boolean,
    nameOf: (Place.Folder) -> String,
    hadPassword: Boolean,
    onSave: (Place.Folder) -> Unit,
) {
    var chosen by remember { mutableStateOf<Place.Folder?>(null) }
    val target = chosen?.takeIf { it in targets } ?: targets.first()
    OutlinedTextField(
        taking.name,
        taking::call,
        Modifier.fillMaxWidth().testTag("pdf-take-name"),
        label = { Text(stringResource(R.string.form_name)) },
        isError = taking.fileName == null,
        supportingText = if ('/' in taking.name) ({ Text(stringResource(R.string.pdf_take_no_slash)) }) else null,
        keyboardOptions = KeyboardOptions(KeyboardCapitalization.Sentences, imeAction = ImeAction.Done),
        singleLine = true,
    )
    if (targets.size > 1 || !isHere(target)) {
        Column(Modifier.selectableGroup()) {
            Text(stringResource(R.string.pdf_take_where), style = MaterialTheme.typography.labelLarge)
            for (one in targets) {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .selectable(one == target, role = Role.RadioButton) {
                            chosen = one
                            taking.forget()
                        }.padding(vertical = 10.dp),
                    Arrangement.spacedBy(12.dp),
                    Alignment.CenterVertically,
                ) {
                    RadioButton(one == target, onClick = null)
                    Text(if (isHere(one)) stringResource(R.string.pdf_take_beside) else nameOf(one))
                }
            }
        }
    }
    taking.problem?.let { ProblemRow(it) }
    taking.saved?.let { name ->
        Row(
            Modifier.semantics { liveRegion = LiveRegionMode.Polite }.testTag("pdf-take-saved"),
            Arrangement.spacedBy(8.dp),
            Alignment.CenterVertically,
        ) {
            Symbol(R.drawable.ic_check_circle_filled, tint = MaterialTheme.colorScheme.primary)
            Text(stringResource(R.string.pdf_take_saved, name))
        }
    }
    Button(
        { onSave(target) },
        Modifier.fillMaxWidth().testTag("pdf-take-save"),
        enabled = taking.pages != null && taking.fileName != null && !taking.isWorking && taking.saved == null,
    ) {
        if (taking.isSaving) {
            CircularProgressIndicator(Modifier.padding(end = 8.dp).size(18.dp), strokeWidth = 2.dp)
            Text(stringResource(R.string.pdf_take_saving))
        } else {
            Text(stringResource(R.string.pdf_take_save))
        }
    }
    val stays = stringResource(R.string.pdf_take_unchanged)
    val note = if (hadPassword) stays + " " + stringResource(R.string.pdf_take_no_password) else stays
    Small(note)
}

@Composable
private fun Small(text: String) =
    Text(text, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall)

/** What is being taken out of a document, and how far that is. */
@Stable
private class PdfTaking(
    private val reader: PdfReader,
    private val inside: PdfFile,
    private val file: Viewed,
) {
    private val ferry = file.ferry
    private val title = lastName(file.path)

    /** The location that is the inside of a vault, when the document is in one. */
    private val vault =
        (file.archive?.locationId ?: file.locationId).takeIf { at ->
            ferry.places.state.value.vaults
                .any { it.vault.locationId == at }
        }

    /** Whether somebody still looks: what ends later says so elsewhere. */
    var isShown = true

    val canSave = inside.rights.copy && inside.rights.assemble
    var numbers by mutableStateOf(PdfPageRange.words(reader.onScreen))
        private set
    val pages get() = PdfPageRange.pages(numbers, reader.count)
    var name by mutableStateOf(suggested())
        private set
    val fileName get() = PdfPageRange.file(name)
    var isSaving by mutableStateOf(false)
        private set
    private var isHanding by mutableStateOf(false)
    val isWorking get() = isSaving || isHanding
    var saved by mutableStateOf<String?>(null)
        private set
    var isCopied by mutableStateOf(false)
        private set
    var problem by mutableStateOf<Problem?>(null)
        private set

    private fun suggested() = PdfPageRange.name(title, pages ?: reader.onScreen)

    fun type(text: String) {
        if (text == numbers) return
        val follows = name.isEmpty() || name == suggested()
        numbers = text
        // A name of the person's own stays.
        if (follows) name = suggested()
        isCopied = false
        forget()
    }

    fun call(typed: String) {
        name = typed
        forget()
    }

    fun forget() {
        saved = null
        problem = null
    }

    /** Goes on when the sheet is closed meanwhile, and then says in a few words how it ended. */
    fun save(
        context: Context,
        to: Place.Folder,
    ) {
        val pages = pages ?: return
        val name = fileName ?: return
        if (isWorking) return
        isSaving = true
        forget()
        onMain {
            try {
                val isPrivate =
                    vault != null ||
                        !ferry.places.state.value
                            .mayRemember(to.locationId)
                ferry.takenPages.save(inside, pages, to.locationId, to.path, name, isPrivate)
                saved = name
                if (!isShown) context.tell(context.getString(R.string.pdf_take_saved, name))
            } catch (error: Exception) {
                if (error.isCancelled()) throw error
                problem = error.why()
                if (!isShown) context.tell(context.getString(R.string.pdf_take_failed))
            } finally {
                isSaving = false
            }
        }
    }

    fun print(context: Context) =
        hand { pages ->
            val size = reader.source?.page(pages.first()) { it.size } ?: return@hand
            val made = ferry.takenPages.make(inside, pages, vault != null)
            val name = if (vault != null) context.getString(R.string.app_name) else title
            try {
                context.print(ferry, made, pages.size, size.width > size.height, name, vault)
            } catch (error: RuntimeException) {
                made.close()
                throw error
            }
        }

    fun copy(context: Context) =
        hand { pages ->
            val from = reader.source ?: return@hand
            val size = from.page(pages.single()) { it.size } ?: return@hand
            val scale = minOf(DOTS / POINTS, LONGEST / maxOf(size.width, size.height))
            val all = Rect(0f, 0f, size.width, size.height)
            val picture =
                from.draw(pages.single(), all, (size.width * scale).toInt(), (size.height * scale).toInt())
                    ?: return@hand
            val made =
                ferry.takenPages.picture(vault != null) { into ->
                    into.outputStream().use {
                        if (!picture.compress(
                                Bitmap.CompressFormat.PNG,
                                100,
                                it,
                            )
                        ) {
                            throw IOException()
                        }
                    }
                }
            picture.recycle()
            val address = FileProvider.getUriForFile(context, "${context.packageName}.files", made)
            val clip = ClipData.newUri(context.contentResolver, "", address)
            // Android then shows no picture of it, and keyboards do not keep it.
            if (vault != null) clip.description.extras = PersistableBundle().apply { putBoolean(IS_SENSITIVE, true) }
            context.getSystemService(ClipboardManager::class.java).setPrimaryClip(clip)
            isCopied = true
        }

    private fun onMain(work: suspend () -> Unit) = ferry.launch { withContext(Dispatchers.Main) { work() } }

    private fun hand(work: suspend (List<Int>) -> Unit) {
        val pages = pages ?: return
        if (isWorking) return
        isHanding = true
        problem = null
        onMain {
            try {
                work(pages)
            } catch (error: Exception) {
                if (error.isCancelled()) throw error
                problem = error.why()
            } finally {
                isHanding = false
            }
        }
    }

    /** A page that cannot be read here has its own words; what the core says has its own too. */
    private fun Exception.why() =
        if (this is TooManyPages) {
            Problem(R.string.pdf_take_too_large, R.string.pdf_take_too_large_advice, "pdf.pages.too-large")
        } else if (this is IOException) {
            Problem(
                R.string.pdf_take_failed,
                R.string.pdf_take_failed_advice,
                "pdf.pages",
            )
        } else {
            problem()
        }

    private fun Context.tell(words: String) = Toast.makeText(applicationContext, words, Toast.LENGTH_LONG).show()

    private companion object {
        /** As sharp as a good print, and not larger than a phone can hold. */
        const val DOTS = 300f
        const val POINTS = 72f
        const val LONGEST = 4096f

        /** `ClipDescription.EXTRA_IS_SENSITIVE`, by its value: Android has the name since 13, and 12 passes over it. */
        const val IS_SENSITIVE = "android.content.extra.IS_SENSITIVE"
    }
}

private suspend fun Viewed.canWrite(to: Place.Folder): Boolean {
    quietly { return ferry.core.isWritable(to.locationId) }
    return false
}
