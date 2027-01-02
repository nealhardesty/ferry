package com.roadwaffle.ferry.ui.editor

import java.util.Base64

/** An SVG as the picture it is. As a picture it runs nothing and fetches nothing, whatever is written in it. */
internal object SvgPage {
    fun page(source: String): String {
        val picture = Base64.getEncoder().encodeToString(source.toByteArray())
        return """
            <!doctype html><html><head><meta charset="utf-8">
            <meta name="viewport" content="width=device-width">
            <meta name="color-scheme" content="light dark">
            <style>
            html,body{height:100%;margin:0}
            body{display:flex;align-items:center;justify-content:center}
            img{max-width:100%;max-height:100%;min-width:30%}
            </style></head>
            <body><img alt="" src="data:image/svg+xml;base64,$picture"></body></html>
            """.trimIndent()
    }
}
