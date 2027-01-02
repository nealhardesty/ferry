package com.roadwaffle.ferry.ui.editor.color

/**
 * The languages Ferry colors. Near ones borrow another's colors, as on the iPhone; whatever is in no list is
 * shown plain.
 */
enum class Language(
    internal val lexer: Lexer?,
    vararg extensions: String,
) {
    PLAIN(null),
    SWIFT(swiftLexer, "swift"),
    RUST(rustLexer, "rs"),
    C(cLexer, "c", "h", "m"),
    CPP(cppLexer, "cpp", "hpp", "cc", "cxx", "hh", "hxx", "mm"),
    JAVA(javaLexer, "java", "kt", "kts", "cs", "dart", "gradle"),
    GO(goLexer, "go"),
    JAVASCRIPT(javascriptLexer, "js", "jsx", "mjs", "cjs"),
    TYPESCRIPT(typescriptLexer, "ts", "tsx", "mts"),
    PYTHON(PythonLexer, "py", "pyi"),
    SHELL(ShellLexer, "sh", "bash", "zsh", "fish", "mk", "makefile", "dockerfile", "gitignore", "syncignore"),
    JSON(JsonLexer, "json", "jsonl", "geojson", "webmanifest"),
    YAML(YamlLexer, "yaml", "yml"),
    TOML(TomlLexer, "toml", "lock", "xcconfig", "ini", "cfg", "conf", "env", "properties"),
    HTML(HtmlLexer, "html", "htm", "xhtml", "xml", "plist", "svg"),
    CSS(CssLexer, "css", "scss", "less"),
    MARKDOWN(MarkdownLexer, "md", "markdown", "mdown"),
    ;

    private val extensions = extensions.toSet()

    companion object {
        fun of(path: String): Language {
            val name = path.substringAfterLast('/').lowercase()
            return of(name, name.substringAfterLast('.'))
        }

        private fun of(
            name: String,
            extension: String,
        ) = entries.firstOrNull { extension in it.extensions || name in it.extensions } ?: PLAIN

        /** What a fence in Markdown or a page names. */
        fun named(words: String): Language? =
            when (val name = words.trim().lowercase()) {
                "" -> null
                "javascript", "ecmascript" -> JAVASCRIPT
                "typescript" -> TYPESCRIPT
                "python", "python3" -> PYTHON
                "rust" -> RUST
                "golang" -> GO
                "shell", "console", "shellscript" -> SHELL
                "c++", "objc", "objective-c", "objectivec" -> CPP
                "kotlin", "csharp", "c#" -> JAVA
                else -> of(name, name).takeIf { it != PLAIN }
            }
    }
}
