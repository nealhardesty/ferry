package com.roadwaffle.ferry.ui.editor.color

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class LexersTest {
    /** The pieces of a text that are not plain, as `ink:words`. */
    private fun Language.inks(text: String): List<String> {
        var state = LineState()
        val found = mutableListOf<String>()
        for (line in text.split("\n")) {
            val inks = Inks()
            state = lexer!!.line(line, state, inks)
            var before = -1
            for (index in 0 until inks.size) {
                assertTrue("starts go up in \"$line\"", inks.start(index) > before)
                before = inks.start(index)
                val end = if (index + 1 < inks.size) inks.start(index + 1) else line.length
                val words = line.substring(minOf(before, line.length), minOf(end, line.length)).trim()
                val ink = inks.ink(index)
                if (words.isNotEmpty() && ink != Ink.TEXT &&
                    ink != Ink.PUNCTUATION
                ) {
                    found += "${ink.name.lowercase()}:$words"
                }
            }
        }
        return found
    }

    private fun Language.has(
        text: String,
        vararg inks: String,
    ) {
        val found = inks(text)
        for (ink in inks) assertTrue("$this should have $ink in $found", ink in found)
    }

    @Test(timeout = 30_000)
    fun `a file is known by its name`() {
        assertEquals(Language.SWIFT, Language.of("a/b/View.swift"))
        assertEquals(Language.JAVA, Language.of("Main.KT"))
        assertEquals(Language.CSS, Language.of("a.scss"))
        assertEquals(Language.HTML, Language.of("drawing.svg"))
        assertEquals(Language.TOML, Language.of("settings.ini"))
        assertEquals(Language.SHELL, Language.of("x/.gitignore"))
        assertEquals(Language.SHELL, Language.of("Dockerfile"))
        assertEquals(Language.PLAIN, Language.of("query.sql"))
        assertEquals(Language.PLAIN, Language.of("script.rb"))
        assertEquals(Language.PLAIN, Language.of("notes"))
        assertEquals(Language.JAVASCRIPT, Language.named("js"))
        assertEquals(Language.CPP, Language.named("C++"))
        assertEquals(null, Language.named("ruby"))
    }

    @Test(timeout = 30_000)
    fun `swift and rust let comments stand in comments`() {
        Language.SWIFT.has(
            "/* a /* b */ c */ let x = #\"raw \" x\"#",
            "comment:/* a /* b */ c */",
            "keyword:let",
            "string:#\"raw \" x\"#",
        )
        Language.SWIFT.has("@State var n: Int = 3.5", "keyword:@State", "type:Int", "number:3.5")
        Language.SWIFT.has("let a = \"\"\"\nlet b\n\"\"\"\nvar c", "string:let b", "keyword:var")
        Language.RUST.has(
            "fn go<'a>(x: &'a str) { println!(\"{}\", 'c'); }",
            "keyword:fn",
            "function:go",
            "type:'a",
            "type:str",
            "function:println",
            "string:\"{}\"",
            "string:'c'",
        )
        Language.RUST.has("let s = r#\"a \"q\"\nlet\"#; let", "string:let\"#", "keyword:let")
    }

    @Test(timeout = 30_000)
    fun `the languages with braces`() {
        Language.C.has("#include <stdio.h>\nint main(void) { return 0x1F; }", "keyword:#include", "string:<stdio.h>")
        Language.C.has("int main(void) { return 0x1F; }", "type:int", "function:main", "keyword:return", "number:0x1F")
        Language.CPP.has(
            "class A : public B { char c = '\\''; };",
            "keyword:class",
            "type:A",
            "keyword:public",
            "string:'\\''",
        )
        Language.JAVA.has(
            "val x = list.size // all\n/* a\nb */ fun f()",
            "keyword:val",
            "property:size",
            "comment:// all",
            "comment:b */",
            "function:f",
        )
        Language.GO.has(
            "func f() { s := `a\n\\`; return }",
            "keyword:func",
            "string:`a",
            "string:\\`",
            "keyword:return",
        )
        Language.JAVASCRIPT.has("const r = /a[/]b/gi, d = a / b / c", "keyword:const", "string:/a[/]b/gi")
        assertEquals("a division is none", 1, Language.JAVASCRIPT.inks("a / b / 2").size)
        Language.TYPESCRIPT.has(
            "interface P { name: string; t: `x\${y}` }",
            "keyword:interface",
            "type:P",
            "type:string",
        )
    }

    @Test(timeout = 30_000)
    fun `python and the shell`() {
        Language.PYTHON.has(
            "@cached\ndef f(a): # note\n    \"\"\"Doc\n    def\"\"\"\n    return f\"x\" + str(1)",
            "keyword:@cached",
            "keyword:def",
            "function:f",
            "comment:# note",
            "string:def\"\"\"",
            "string:f\"x\"",
            "type:str",
            "number:1",
        )
        Language.SHELL.has(
            "if [ -n \"\$A\" ]; then echo \$B; fi # done\nNAME=x make all",
            "keyword:if",
            "keyword:then",
            "function:echo",
            "property:\$B",
            "keyword:fi",
            "comment:# done",
            "property:NAME",
            "function:make",
        )
        Language.SHELL.has("cat <<EOF > x\nif this\nEOF\nif", "string:if this", "keyword:if")
    }

    @Test(timeout = 30_000)
    fun `data and settings`() {
        Language.JSON.has(
            "{\"a\": \"b\", \"n\": -1.5e+3, \"t\": true}",
            "property:\"a\"",
            "string:\"b\"",
            "number:-1.5e+3",
            "keyword:true",
        )
        Language.YAML.has(
            "# top\nname: Ferry # x\nlist:\n  - one\n  - 2\ntext: |\n  key: no\nnext: yes",
            "comment:# top",
            "property:name",
            "string:Ferry",
            "comment:# x",
            "string:one",
            "number:2",
            "string:key: no",
            "property:next",
            "keyword:yes",
        )
        Language.TOML.has(
            "[a.b]\nname = \"x\" # y\nlist = [\n  1,\n]\non = true\n; old",
            "type:[a.b]",
            "property:name",
            "string:\"x\"",
            "comment:# y",
            "number:1",
            "property:on",
            "keyword:true",
            "comment:; old",
        )
    }

    @Test(timeout = 30_000)
    fun `a page with what is in it`() {
        val page =
            "<!-- a\nb --><p class=\"big\" id=x>Tea &amp; <b>if</b></p>\n" +
                "<script>\nlet a = 1\n</script>\n<style>a { color: red }</style>"
        Language.HTML.has(
            page,
            "comment:<!-- a",
            "comment:b -->",
            "keyword:p",
            "property:class",
            "string:\"big\"",
            "string:x",
            "number:&amp;",
            "keyword:let",
            "number:1",
            "property:color",
            "keyword:style",
        )
        assertTrue("words on a page are no code", "keyword:if" !in Language.HTML.inks(page))
        Language.HTML.has("<a href='x\ny'>", "string:'x", "string:y'")
    }

    @Test(timeout = 30_000)
    fun `styles, one in the other`() {
        Language.CSS.has(
            ".big a:hover { margin: -4px 50%; color: #fff; background: url(x.png) }\n@media x { b { c: d } }\n/* n\nm */ \$v: 3px;",
            "type:.big",
            "keyword:a",
            "property:margin",
            "number:-4px",
            "number:50%",
            "number:#fff",
            "function:url",
            "keyword:@media",
            "comment:m */",
            "property:\$v",
            "number:3px",
        )
    }

    @Test(timeout = 30_000)
    fun `markdown with code in it`() {
        Language.MARKDOWN.has(
            "---\ntitle: Tea\n---\n# Head\n**bold** and *thin* `code` [a](b) https://x.y/z.\n- [x] done\n```js\nlet a\n```\nlet b",
            "property:title",
            "heading:# Head",
            "strong:**bold**",
            "emphasis:*thin*",
            "string:`code`",
            "link:[a](b)",
            "link:https://x.y/z",
            "keyword:- [x]",
            "keyword:let",
        )
        val inks = Language.MARKDOWN.inks("```js\nlet a\n```\nlet b\nsnake_case_name 2 * 3 * 4")
        assertEquals("the code ends where its fence does", listOf("type:js", "keyword:let"), inks)
        assertEquals("a rule in the middle is no head", emptyList<String>(), Language.MARKDOWN.inks("a\n---\nb: c"))
    }

    /** Whatever is in a file, its colors are found, and no lexer stops or goes past the end of a line. */
    @Test(timeout = 30_000)
    fun `no text makes a lexer stumble`() {
        val pieces =
            "\"'`<>/\\*#{}()[]=:;,.-_|&$@!~^%+?\t 0aZ\u00e9\u6e21".toList() +
                listOf("/*", "*/", "<!--", "\"\"\"", "```", "---", "<script>", "</script>")
        val random = java.util.Random(7)
        for (language in Language.entries.filter { it.lexer != null }) {
            repeat(400) {
                val text =
                    (0..random.nextInt(60)).joinToString("") {
                        if (random.nextInt(9) ==
                            0
                        ) {
                            "\n"
                        } else {
                            pieces[random.nextInt(pieces.size)].toString()
                        }
                    }
                language.inks(text)
            }
        }
    }

    /** A dollar that begins no name was read again and again, for ever (found by the test above, 2027-01-01). */
    @Test(timeout = 30_000)
    fun `a dollar at the end of a line or before a parenthesis is passed`() {
        for (line in listOf("$", "echo $", "$(date)", "a=$(", "\"$\" $", "$$")) Language.SHELL.inks(line)
        assertEquals(listOf("function:echo", "function:date"), Language.SHELL.inks("echo $(date)"))
    }

    /** Every lexer gets past every sign, wherever it stands and whatever follows or ends the line. */
    @Test(timeout = 30_000)
    fun `three signs in any order never hold a lexer up`() {
        val signs = "\"'`<>/\\*#{}()[]=:;,.-_|&$@!~%+ 0a\u00e9"
        for (language in Language.entries.filter { it.lexer != null }) {
            for (one in signs) {
                for (two in signs) {
                    for (three in signs) language.lexer!!.line("$one$two$three", LineState(), Inks())
                }
            }
        }
    }
}
