package com.roadwaffle.ferry.ui.viewers

import android.annotation.SuppressLint
import android.content.ActivityNotFoundException
import android.content.Intent
import android.graphics.Color
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Checkbox
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.words.lastName
import com.roadwaffle.ferry.words.unreadable

/** Markdown and HTML as the page they make, with the source one tap away (SPEC §22.1). */
@Composable
fun PageViewer(
    file: Viewed,
    modifier: Modifier = Modifier,
) {
    val markdown = file.path.substringAfterLast('.').lowercase() in setOf("md", "markdown")
    val text by file.text()
    var source by rememberSaveable(file.path) { mutableStateOf(false) }
    // For this file, this time: what it was allowed is not remembered.
    var may by remember(file.path) { mutableStateOf(PageMay()) }
    val shown = text ?: return Waiting(modifier)
    Column(modifier) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 16.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            SingleChoiceSegmentedButtonRow {
                for ((index, words) in listOf(R.string.page_page, R.string.page_source).withIndex()) {
                    SegmentedButton(
                        selected = source == (index == 1),
                        onClick = { source = index == 1 },
                        shape = SegmentedButtonDefaults.itemShape(index, 2),
                    ) { Text(stringResource(words)) }
                }
            }
            Spacer(Modifier.weight(1f))
            if (!markdown && !source) {
                Box {
                    var opens by remember { mutableStateOf(false) }
                    SymbolButton(R.drawable.ic_settings, R.string.page_may) { opens = true }
                    DropdownMenu(opens, { opens = false }) {
                        Allowed(R.string.page_scripts, may.scripts) { may = may.withScripts(it) }
                        Allowed(R.string.page_internet, may.internet) { may = may.withInternet(it) }
                    }
                }
            }
        }
        val space = Modifier.weight(1f).fillMaxWidth()
        if (source) {
            Lines(shown, space)
        } else {
            val html = remember(shown) { if (markdown) MarkdownPage.page(shown, lastName(file.path)) else shown }
            // Another view for each answer: nothing a page began under one goes on under the other.
            key(html, may) {
                Page(html, may, plain = markdown, space) { file.onProblem(unreadable) }
            }
        }
    }
}

@Composable
private fun Allowed(
    @StringRes words: Int,
    on: Boolean,
    onChange: (Boolean) -> Unit,
) = DropdownMenuItem(
    { Text(stringResource(words)) },
    { onChange(!on) },
    trailingIcon = { Checkbox(on, onCheckedChange = null) },
)

/**
 * The fence round a page from a file. It is handed over as text with no address of its own, so it has no file to
 * be relative to and none it can read. Without the internet nothing is fetched and nothing is sent, and no script
 * runs ([PageMay]). It keeps nothing, and goes nowhere: a link that is tapped opens in the browser.
 */
@SuppressLint("SetJavaScriptEnabled") // Only when the person switches it on for this file.
@Composable
private fun Page(
    html: String,
    may: PageMay,
    /** Ferry's own page, in the app's colors. One from elsewhere is drawn for white paper. */
    plain: Boolean,
    modifier: Modifier,
    onGone: () -> Unit,
) {
    val zoom = (LocalDensity.current.fontScale * 100).toInt()
    AndroidView(
        factory = { context ->
            WebView(context).apply {
                settings.apply {
                    javaScriptEnabled = may.scripts
                    javaScriptCanOpenWindowsAutomatically = false
                    allowFileAccess = false
                    allowContentAccess = false
                    blockNetworkLoads = !may.internet
                    domStorageEnabled = false
                    cacheMode = WebSettings.LOAD_NO_CACHE
                    setGeolocationEnabled(false)
                    mediaPlaybackRequiresUserGesture = true
                    builtInZoomControls = true
                    displayZoomControls = false
                    useWideViewPort = true
                    loadWithOverviewMode = true
                }
                setBackgroundColor(if (plain) Color.TRANSPARENT else Color.WHITE)
                webViewClient = Fence(may.internet, onGone)
                loadDataWithBaseURL(
                    null,
                    if (may.internet) html else PageFence.sealed(html),
                    "text/html",
                    "utf-8",
                    null,
                )
            }
        },
        modifier = modifier.testTag("page"),
        update = { it.settings.textZoom = zoom },
        onRelease = { it.destroy() },
    )
}

private class Fence(
    private val internet: Boolean,
    private val onGone: () -> Unit,
) : WebViewClient() {
    override fun shouldOverrideUrlLoading(
        view: WebView,
        request: WebResourceRequest,
    ): Boolean {
        // A frame in the page is a load like any other.
        if (!request.isForMainFrame) return false
        if (request.hasGesture() && PageFence.opensOutside(request.url.toString())) {
            try {
                view.context.startActivity(
                    Intent(Intent.ACTION_VIEW, request.url).addCategory(Intent.CATEGORY_BROWSABLE),
                )
            } catch (_: ActivityNotFoundException) {
                // No browser: the page stays.
            }
        }
        return true
    }

    override fun shouldInterceptRequest(
        view: WebView,
        request: WebResourceRequest,
    ): WebResourceResponse? =
        if (PageFence.mayLoad(request.url.scheme, internet)) null else WebResourceResponse(null, null, null)

    /** A page that broke its own process takes only itself along, not Ferry. */
    override fun onRenderProcessGone(
        view: WebView,
        detail: RenderProcessGoneDetail,
    ): Boolean {
        onGone()
        return true
    }
}

/**
 * What a person let one page do. A script never runs without the internet: a WebView has no way to keep one from
 * sending by WebRTC, which passes by the view, by its settings and by the page's own rule (SPEC §27, 2026-12-31).
 * So scripts bring the internet with them, where the person sees it, and go when it goes.
 */
@ConsistentCopyVisibility
data class PageMay private constructor(
    val scripts: Boolean,
    val internet: Boolean,
) {
    constructor() : this(false, false)

    fun withScripts(on: Boolean) = PageMay(on, internet || on)

    fun withInternet(on: Boolean) = PageMay(scripts && on, on)
}

/** What a page may do, apart from the view that shows it. */
object PageFence {
    private val inside = setOf("about", "data", "blob")

    fun mayLoad(
        scheme: String?,
        internet: Boolean,
    ) = scheme?.lowercase() in inside || (internet && scheme?.lowercase() in setOf("http", "https"))

    fun opensOutside(address: String) = address.substringBefore(':').lowercase() in setOf("http", "https", "mailto")

    /** With a rule in its head that lets nothing out, for what does not pass by the view. */
    fun sealed(html: String): String {
        val type = Regex("^\\s*<!doctype[^>]*>", RegexOption.IGNORE_CASE).find(html)
        // After the document's type, or the page would be drawn by the rules of an older time.
        val at = type?.range?.last?.plus(1) ?: 0
        return html.substring(0, at) + RULE + html.substring(at)
    }

    private const val RULE =
        "<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'; " +
            "img-src data: blob:; font-src data:; media-src data: blob:\">"
}
