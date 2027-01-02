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
            body{margin:0}
            img{display:block;box-sizing:border-box;width:100vw;height:100vh;padding:16px;object-fit:contain}
            </style></head>
            <body><img alt="" src="data:image/svg+xml;base64,$picture"></body></html>
            """.trimIndent()
    }
}
