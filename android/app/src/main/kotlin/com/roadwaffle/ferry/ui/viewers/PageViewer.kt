package com.roadwaffle.ferry.ui.viewers

import android.annotation.SuppressLint
import android.content.ActivityNotFoundException
import android.content.Intent
import android.graphics.Color
import android.view.ViewGroup
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Box
import androidx.compose.material3.Checkbox
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.viewinterop.AndroidView
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.common.SymbolButton

/** What a page from a file may do. Nothing of it is remembered. */
@Composable
internal fun PageMayButton(
    may: PageMay,
    onMay: (PageMay) -> Unit,
) = Box {
    var opens by remember { mutableStateOf(false) }
    SymbolButton(R.drawable.ic_settings, R.string.page_may) { opens = true }
    DropdownMenu(opens, { opens = false }) {
        Allowed(R.string.page_scripts, may.scripts) { onMay(may.withScripts(it)) }
        Allowed(R.string.page_internet, may.internet) { onMay(may.withInternet(it)) }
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
internal fun PageView(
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
                // One that wraps its page tells the page a height of zero, and whatever is as high as the view is gone.
                layoutParams = ViewGroup.LayoutParams(MATCH_PARENT, MATCH_PARENT)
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
            }
        },
        modifier = modifier.testTag("page"),
        update = {
            it.settings.textZoom = zoom
            (it.webViewClient as Fence).load(it, if (may.internet) html else PageFence.sealed(html))
        },
        onRelease = { it.destroy() },
    )
}

private class Fence(
    private val internet: Boolean,
    private val onGone: () -> Unit,
) : WebViewClient() {
    private var shown: String? = null
    private var scrolled = 0

    /** A text that is typed in beside its page is loaded again and again, and the page stays where it was. */
    fun load(
        view: WebView,
        html: String,
    ) {
        if (html == shown) return
        scrolled = if (shown == null) 0 else view.scrollY
        shown = html
        view.loadDataWithBaseURL(null, html, "text/html", "utf-8", null)
    }

    override fun onPageFinished(
        view: WebView,
        url: String?,
    ) {
        // Its height is known only with the next picture of it.
        if (scrolled > 0) view.postVisualStateCallback(0, Back(view, scrolled))
    }

    private class Back(
        private val view: WebView,
        private val to: Int,
    ) : WebView.VisualStateCallback() {
        override fun onComplete(requestId: Long) = view.scrollTo(0, to)
    }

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
