// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::TestDb;

/// The Markdown of the doc comment `raw` on a class of `language`.
fn shown(language: Language, raw: &str) -> String {
    let text = format!("{raw}\nclass Documented {{}}\n");
    let mut db = TestDb::new();
    let file = db.add_file_lang(&text, language).0;
    db.seal_workspace();
    let parse = vlie_parse_queries::queries::diet_cst(db.db(), file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let nodes = vlie_item_tree::declaration_nodes(&root, language);
    vlie_ide_declaration_rendering::hover::node_documentation(&nodes[0], language)
        .unwrap_or_default()
}

fn java(raw: &str) -> String {
    shown(Language::Java, raw)
}

fn kotlin(raw: &str) -> String {
    shown(Language::Kotlin, raw)
}

/// Text that is code is no HTML: type arguments and comparisons stay, and a
/// span takes as many backticks as its text needs.
#[test]
fn javadoc_code_keeps_its_text() {
    assert_eq!(
        java(
            "/** Uses {@code List<String>}, {@code a < b && c > d}, {@code .java}, {@code ...},\n \
             * {@literal a`b} and <code>Map&lt;K, V&gt;</code>. */"
        ),
        "Uses `List<String>`, `a < b && c > d`, `.java`, `...`,\n\
         ``a`b`` and `Map<K, V>`."
    );
    assert_eq!(
        java(
            "/** <code>a {@link java.util.List#add add} b</code>, {@link A#b C# and {@code d}}. */"
        ),
        "`a add b`, `C# and d`."
    );
}

/// A preformatted block is shown as code: with an attribute on its tag, with
/// a line that starts with `@` inside its inline tag, with its entities and
/// blank lines.
#[test]
fn javadoc_preformatted_code_is_a_block() {
    assert_eq!(
        java(
            "/**\n * Run:\n * <pre class=\"code\">{@code\n *   @Override\n *   List<String> f();\n * }</pre>\n \
             * <PRE><code>\n * Map&lt;K, V&gt; m;\n *\n *\n * {@literal @}A\n * </code></PRE>\n * @return x\n */"
        ),
        "Run:\n\n```\n  @Override\n  List<String> f();\n```\n\n\
         ```\nMap<K, V> m;\n\n\n@A\n```\n\n**Returns** x"
    );
}

/// The inline tags that hold text or a whole example read as one.
#[test]
fn javadoc_text_tags_and_snippets() {
    assert_eq!(
        java("/** {@return the {@code int} value} */"),
        "Returns the `int` value."
    );
    assert_eq!(
        java("/** {@summary Adds {@code a}.} More. {@inheritDoc} */"),
        "Adds `a`. More. `{@inheritDoc}`"
    );
    assert_eq!(
        java(
            "/** Try:\n * {@snippet lang=\"java\" id='a:b' :\n * @A void f() {\n * }\n * }\n * @see B */"
        ),
        "Try:\n\n```\n@A void f() {\n}\n```\n\n**See also**\n- B"
    );
}

/// What isn't a tag is text: an operator, a type's arguments, an unfinished
/// inline tag or element, and an `@` that starts no tag name.
#[test]
fn malformed_javadoc_keeps_its_text() {
    for (raw, expected) in [
        ("If a < b and c > d.", "If a < b and c > d."),
        ("A Map<K, V> of all.", "A Map\\<K, V> of all."),
        ("An {@code open <b>tag</b>", "An {@code open **tag**"),
        ("An open <a href=\"x", "An open \\<a href=\"x"),
        ("An open <pre>x < y", "An open\n\n```\nx < y\n```"),
        ("An open <code>x", "An open x"),
        ("An <!-- hidden --> x <!-- open", "An  x <!-- open"),
        ("Mail\n * @ home", "Mail\n@ home"),
        ("one<br/>two<p/>three", "one\n\ntwo\n\nthree"),
    ] {
        assert_eq!(java(&format!("/** {raw} */")), expected);
    }
}

/// The frame of a comment is every `*` of a line's start and of the closing
/// `**/`; one in the first line's text is the text's.
#[test]
fn a_comment_loses_only_its_frame() {
    assert_eq!(kotlin("/** *Emphasis* here. **/"), "*Emphasis* here.");
    assert_eq!(java("/*****\n ** Starred.\n *****/"), "Starred.");
    assert_eq!(kotlin("/**\n * * item\n */"), "* item");
}

/// KDoc is Markdown: no tag starts in its code, no HTML is read there, and
/// neither a link in angle brackets nor a type loses its text.
#[test]
fn kdoc_code_is_kept_as_written() {
    assert_eq!(
        kotlin(
            "/**\n * A `Map<K, V>`, a List<String>, <https://a.b/c>.<p>Next.\n *\n * ```kotlin\n * @Test\n \
             * val x: List<Int> = 1\n * ```\n *\n * After:\n *\n *     @A val y: List<B>\n *\n * @return x\n */"
        ),
        "A `Map<K, V>`, a List\\<String>, <https://a.b/c>.\n\nNext.\n\n\
         ```kotlin\n@Test\nval x: List<Int> = 1\n```\n\nAfter:\n\n    @A val y: List<B>\n\n**Returns** x"
    );
}

/// The subject of a tag can follow its name without a space (KDoc), a tag's
/// text is read as the description is, and each tag's text is kept.
#[test]
fn block_tags_keep_their_whole_text() {
    assert_eq!(
        kotlin(
            "/**\n * @param[name] the name\n * @throws[Error] always\n * @param\tother\tthe rest\n */"
        ),
        "**Parameters**\n- `name` the name\n- `other` the rest\n\n**Throws**\n- `Error` always"
    );
    assert_eq!(
        java(
            "/**\n * @param <T> the <code>List&lt;X&gt;</code>\n *     of it\n * @param x\n \
             * @throws {@link B} never\n * @return -1 or\n *   <pre>\n *   a;\n *   b;</pre>\n * @return 2\n */"
        ),
        "**Parameters**\n- `<T>` the `List<X>` of it\n- `x`\n\n\
         **Returns** -1 or\n\n```\n  a;\n  b;\n```\n2\n\n**Throws**\n- `B` never"
    );
    assert_eq!(
        kotlin("/**\n * @return\n * ```\n * @A\n * f()\n * ```\n * @receiver r\n */"),
        "**Receiver** r\n\n**Returns**\n\n```\n@A\nf()\n```"
    );
}

/// REQ-9843: a reference with a parameter list and a bracketed subject of a
/// tag are links, whole.
#[test]
fn block_tag_references_are_whole_links() {
    for (language, text, expected) in [
        (
            Language::Java,
            "class B { void g(int a, int b) {} }\nclass A {\n  /** @see B#g(int, int) the one\n   */\n  void run() {}\n  void use() { run(); }\n}",
            "- [`B.g(int, int)`](to:g) the one",
        ),
        (
            Language::Kotlin,
            "class B\nclass A {\n  /** @throws [B] when\n   * @throws [Nope] never */\n  fun run() {}\n  fun use() { run(); }\n}",
            "- [`B`](to:B) when\n- `Nope` never",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(text, language).0;
        db.seal_workspace();
        let uri = |found: &vlie_ide_symbol_queries::Destination| match found {
            vlie_ide_symbol_queries::Destination::Workspace(t) => {
                Some(format!("to:{}", &text[t.focus_range]))
            }
            vlie_ide_symbol_queries::Destination::Library(_) => None,
        };
        let at = rowan::TextSize::from(text.find("run();").unwrap() as u32);
        let hover =
            vlie_ide_declaration_rendering::hover_linked(db.db(), file, at, Some(&uri)).unwrap();
        assert!(hover.markdown.ends_with(expected), "{}", hover.markdown);
    }
}

/// Every prefix of a comment full of markup is read to its end, and a long
/// run of unfinished markup in time that grows with its length.
#[test]
fn unfinished_markup_ends() {
    let rich = "a `b` {@code c{d}} <pre>{@link E#f(g, h) i} &lt;</pre> <code>j</code> <!-- k --> [l] \
                {@return {@summary m} é} \\{@n ``o`` <p>\n@param p q\n@see r#s(t)\n```\nu\n```\n~~~";
    for end in (0..=rich.len()).filter(|&end| rich.is_char_boundary(end)) {
        let prefix = &rich[..end];
        java(&format!("/** {prefix} */"));
        kotlin(&format!("/** {prefix} */"));
        java(&format!("/// {}", prefix.replace('\n', "\n/// ")));
    }
    for piece in [
        "<p ",
        "<!-- ",
        "<code>",
        "{@code ",
        "{@return ",
        "`a ",
        "[",
        "</",
        "&",
    ] {
        let long = format!("/** {}end */", piece.repeat(50_000));
        assert!(java(&long).ends_with("end"), "{piece}");
        assert!(kotlin(&long).ends_with("end"), "{piece}");
    }
}

/// REQ-8768: inline tags, elements and block tags read as CommonMark.
#[test]
fn doc_markup_becomes_commonmark() {
    let doc = "/**\n * See {@link java.util.List#add list add} and <b>this</b>.\n * <pre>\n * x();\n * </pre>\n * @throws IOException when the disk fails\n * @see Other\n */";
    assert_eq!(
        java(doc),
        "See `list add` and **this**.\n\n```\nx();\n```\n\n**Throws**\n- `IOException` when the disk fails\n\n**See also**\n- Other"
    );
}

/// A link whose parameter list holds a space shows its whole
/// reference, and a code span keeps the braces it holds (REQ-8767).
#[test]
fn inline_tags_keep_parameter_lists_and_nested_braces() {
    assert_eq!(
        java("/** See {@link Strings#pad(String, int)}. */"),
        "See `Strings.pad(String, int)`."
    );
    assert_eq!(
        java("/** {@link Strings#pad(String, int) the padder} */"),
        "`the padder`"
    );
    assert_eq!(
        java("/** {@code Map<K, V> m = {}} */"),
        "`Map<K, V> m = {}`"
    );
}

/// KDoc's own block tags each have their section.
#[test]
fn kdoc_block_tags_have_sections() {
    let raw = "/** Description.\n * @property [value] Stored value.\n * @constructor Creates it.\n * @sample example\n * @suppress Internal details.\n */";
    let rendered = kotlin(raw);
    for expected in [
        "**Properties**\n- `value` Stored value.",
        "**Constructor** Creates it.",
        "**Samples**\n- example",
        "**Suppress** Internal details.",
    ] {
        assert!(rendered.contains(expected), "{rendered}");
    }
}

/// A line that starts with `@` in a closed code element or fence is code, as
/// an annotation in an example is, and the tags after the code are tags. The
/// code can start on a tag's own line.
#[test]
fn a_line_of_code_starts_no_block_tag() {
    let code = "@Override\n * public String toString() {\n *   return \"\";\n * }";
    let shown = "```\n@Override\npublic String toString() {\n  return \"\";\n}\n```";
    for (open, close) in [
        ("<pre>", "</pre>"),
        ("<PRE class=\"x\">", "</Pre >"),
        ("<pre><code>", "</code></pre>"),
        ("<pre>{@code", "}</pre>"),
        ("{@snippet :", "}"),
        ("```", "```"),
    ] {
        let raw = format!("/**\n * Run:\n * {open}\n * {code}\n * {close}\n * @return x\n */");
        for text in [java(&raw), kotlin(&raw)] {
            let blank = if open == "```" { "" } else { "\n" };
            assert_eq!(
                text,
                format!("Run:\n{blank}{shown}\n\n**Returns** x"),
                "{raw}"
            );
        }
    }
    assert_eq!(
        java("/**\n * @return like <pre>\n * @A\n * f();\n * </pre>\n * @see B\n */"),
        "**Returns** like\n\n```\n@A\nf();\n```\n\n**See also**\n- B"
    );
}

/// Inline code can cover several lines too: a closed element in both
/// languages, and in Markdown a code span within one paragraph.
#[test]
fn a_line_of_an_inline_code_span_starts_no_block_tag() {
    for element in ["code", "tt"] {
        let raw = format!("/**\n * Use <{element}>\n * @A B\n * c</{element}>.\n * @return x\n */");
        for text in [java(&raw), kotlin(&raw)] {
            assert_eq!(text, "Use `@A B c`.\n\n**Returns** x");
        }
    }
    assert_eq!(
        kotlin("/**\n * Use `a\n * @A b` here.\n * @return x\n */"),
        "Use `a\n@A b` here.\n\n**Returns** x"
    );
    assert_eq!(
        java("/// Use ``a\n/// @A ` b`` here.\n/// @return x"),
        "Use ``a\n@A ` b`` here.\n\n**Returns** x"
    );
    assert_eq!(
        java("/**\n * A <!--\n * @return y\n * --> b.\n * @return x\n */"),
        "A  b.\n\n**Returns** x"
    );
}

/// Code without its end hides no tag: an element that the next one of its
/// name or no end tag follows, an end tag that is itself code, a backtick
/// that nothing in its paragraph closes, and one of a Javadoc comment, where
/// it is plain text.
#[test]
fn unclosed_code_hides_no_block_tag() {
    for (open, shown) in [
        ("<pre>", "Run:\n\n```\n x();\n```"),
        ("<code>", "Run:\n\n x();"),
        ("{@code", "Run:\n{@code\n x();"),
        ("<pre", "Run:\n\\<pre\n x();"),
    ] {
        for end in [
            "",
            "\n * @see A <pre>b</pre> <code>c</code>",
            "\n * @see A {@code </pre></code>}",
        ] {
            let raw = format!(
                "/**\n * Run:\n * {open}\n *  x();\n * @param p the p\n * @return r{end}\n */"
            );
            for text in [java(&raw), kotlin(&raw)] {
                let tags = "\n\n**Returns** r\n\n";
                assert!(text.starts_with(shown), "{raw}\n{text}");
                assert!(
                    text.contains("\n\n**Parameters**\n- `p` the p\n"),
                    "{raw}\n{text}"
                );
                assert!(format!("{text}\n\n").contains(tags), "{raw}\n{text}");
            }
        }
    }
    assert_eq!(
        java("/**\n * A `name' of\n * @param x the `other'\n */"),
        "A `name' of\n\n**Parameters**\n- `x` the `other'"
    );
    assert_eq!(
        kotlin("/**\n * A `name of\n *\n * @param x the `other\n */"),
        "A `name of\n\n**Parameters**\n- `x` the `other"
    );
    // The end tag of the second element is not the first one's.
    assert_eq!(
        java("/** <pre>a<pre>b</pre>c */"),
        "```\na\n```\n\n```\nb\n```\n\nc"
    );
    // An end tag in a literal tag is its text.
    assert_eq!(
        java("/** <pre>a {@code </pre>}\n * @B\n * </pre> c */"),
        "```\na </pre>\n@B\n```\n\nc"
    );
}

/// A preformatted block of a KDoc comment is one block, whatever its blank
/// lines and indentation would mean outside it.
#[test]
fn a_kdoc_preformatted_block_holds_blank_and_indented_lines() {
    assert_eq!(
        kotlin("/**\n * <pre>\n * a &lt; b\n *\n *     @C d\n *     </pre>\n * @return x\n */"),
        "```\na < b\n\n    @C d\n```\n\n**Returns** x"
    );
}

#[test]
fn quoted_html_attributes_do_not_finish_the_element() {
    for (open, close, inside, expected) in [
        (
            r#"<pre data-expression="a > b < c">"#,
            "</pre>",
            "x();",
            "```\nx();\n```",
        ),
        (
            "<code title='left > right < end'>",
            "</code>",
            "a &lt; b",
            "`a < b`",
        ),
        (r#"<b title = "a > b">"#, "</b>", "bold", "**bold**"),
        (
            r#"<em title='tricky <tag>' data-label=">">"#,
            "</em>",
            "emphasis",
            "*emphasis*",
        ),
    ] {
        let raw = format!("/** {open}{inside}{close} */");
        assert_eq!(java(&raw), expected, "{raw}");
        assert_eq!(kotlin(&raw), expected, "{raw}");
    }
}

#[test]
fn code_elements_decode_entities_and_choose_safe_delimiters() {
    for (raw, expected) in [
        (
            "<code>&#65; &#x3b2; &#X1F642; &lt;&gt;&amp;&quot;&apos;&commat;</code>",
            "`A β 🙂 <>&\"'@`",
        ),
        (
            "<tt>&#xD800; &#1114112; &unknown; &amp</tt>",
            "`&#xD800; &#1114112; &unknown; &amp`",
        ),
        ("{@code `name`}", "`` `name` ``"),
        (
            "<pre>````\n{@literal a} &lt; b\n````</pre>",
            "`````\n````\na < b\n````\n`````",
        ),
        (
            "{@snippet file='example:File.java' region=\"main\"}",
            "`file='example:File.java' region=\"main\"`",
        ),
        ("{@unknown} {@unknown value}", "`{@unknown}` `value`"),
    ] {
        let comment = format!("/** {raw} */");
        assert_eq!(java(&comment), expected, "{raw}");
        assert_eq!(kotlin(&comment), expected, "{raw}");
    }
}

#[test]
fn html_sections_and_block_tags_preserve_their_content_and_order() {
    let raw = "/** Before<ul><li>one <strong>bold</strong></li><li><em>two</em></li></ul><p>After.\n * @exception Error explanation\n * @returns result\n * @param x first\n *     continued\n *\n * next paragraph\n * @since old\n * omitted details\n * @param y second\n */";
    let expected = "Before\n- one **bold**\n- *two*\n\nAfter.\n\n**Parameters**\n- `x` first continued\n\n  next paragraph\n- `y` second\n\n**Returns** result\n\n**Throws**\n- `Error` explanation";
    assert_eq!(java(raw), expected);
    assert_eq!(kotlin(raw), expected);
}

#[test]
fn java_markdown_comment_preserves_html_and_code_examples() {
    let raw = "///    Intro <b>HTML</b> and {@code int}.\n///\n///    ~~~~java\n///    @A {@code unchanged}\n///    ~~~\n///    @B\n///    ~~~~\n///\n///        @C {@code untouched}\n///        int n = 1;\n///\n///    @return result";
    let expected = "Intro <b>HTML</b> and `int`.\n\n~~~~java\n@A {@code unchanged}\n~~~\n@B\n~~~~\n\n    @C {@code untouched}\n    int n = 1;\n\n**Returns** result";
    assert_eq!(java(raw), expected);
}

#[test]
fn markdown_block_tags_keep_indented_examples() {
    let body =
        "@return explanation\n *\n *     @A\n *     val n = 1\n *\n * Details.\n * @see Other";
    let expected =
        "**Returns** explanation\n\n    @A\n    val n = 1\n\nDetails.\n\n**See also**\n- Other";
    assert_eq!(kotlin(&format!("/** {body} */")), expected);
    let markdown = format!("/// {}", body.replace("\n *", "\n///"));
    assert_eq!(java(&markdown), expected);

    let body = "@return\n *\n *     @A\n *     val n = 1\n * @see Other";
    let expected = "**Returns**\n\n    @A\n    val n = 1\n\n**See also**\n- Other";
    assert_eq!(kotlin(&format!("/** {body} */")), expected);
    let markdown = format!("/// {}", body.replace("\n *", "\n///"));
    assert_eq!(java(&markdown), expected);

    let body = "@param x example:\n *\n *     @A\n *     f()\n * @param y other";
    let expected = "**Parameters**\n- `x` example:\n\n      @A\n      f()\n- `y` other";
    assert_eq!(kotlin(&format!("/** {body} */")), expected);
    let markdown = format!("/// {}", body.replace("\n *", "\n///"));
    assert_eq!(java(&markdown), expected);
}

#[test]
fn markdown_escapes_and_unclosed_fences_protect_code() {
    let raw = "/** Escaped \\{@code x} and `a`.\n *\n * ~~~\n * @return text in code\n * {@code also code}\n */";
    assert_eq!(
        kotlin(raw),
        "Escaped \\{@code x} and `a`.\n\n~~~\n@return text in code\n{@code also code}"
    );
    let raw = "/// Escaped \\{@code x} and `a`.\n///\n/// ~~~\n/// @return text in code\n/// {@code also code}";
    assert_eq!(
        java(raw),
        "Escaped \\{@code x} and `a`.\n\n~~~\n@return text in code\n{@code also code}"
    );
}

#[test]
fn an_indented_fence_marker_is_literal_code_and_cannot_hide_following_tags() {
    let expected = "Before.\n\n    ```\n    @A\n\n**Returns** x";
    assert_eq!(
        kotlin("/** Before.\n *\n *     ```\n *     @A\n *\n * @return x\n */"),
        expected
    );
    assert_eq!(
        java("/// Before.\n///\n///     ```\n///     @A\n///\n/// @return x"),
        expected
    );
}

#[test]
fn html_preformatted_closing_tag_whitespace_keeps_indented_code_together() {
    let raw = "/**\n * <PRE title='a > b'>\n * first\n *\n *     @A literal\n * </Pre >\n * @return x\n */";
    let expected = "```\nfirst\n\n    @A literal\n```\n\n**Returns** x";
    assert_eq!(kotlin(raw), expected);
    assert_eq!(java(raw), expected);
    let markdown =
        "/// <PRE title='a > b'>\n/// first\n///\n///     @A literal\n/// </Pre >\n/// @return x";
    assert_eq!(
        java(markdown),
        "<PRE title='a > b'>\nfirst\n\n    @A literal\n</Pre >\n\n**Returns** x"
    );
}

#[test]
fn nested_and_reopened_code_markup_keeps_text_and_following_tags() {
    let raw = "/** Before <code>&lt;A&gt; <code>B</code> after C.\n * @return result */";
    for rendered in [java(raw), kotlin(raw)] {
        assert_eq!(
            rendered,
            "Before &lt;A&gt; `B` after C.\n\n**Returns** result"
        );
    }
    let raw = "/** {@return {@summary {@code a{b}}} and {@literal <c>}} */";
    assert_eq!(java(raw), "Returns `a{b}` and `<c>`.");
}
