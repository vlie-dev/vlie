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
    super::node_documentation(&nodes[0], language).unwrap_or_default()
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
        let uri = |found: &crate::Destination| match found {
            crate::Destination::Workspace(t) => Some(format!("to:{}", &text[t.focus_range])),
            crate::Destination::Library(_) => None,
        };
        let at = rowan::TextSize::from(text.find("run();").unwrap() as u32);
        let hover = crate::hover_linked(db.db(), file, at, Some(&uri)).unwrap();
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

/// Every search for what ends a piece of markup reads a part of the comment
/// once: the text that all searches read grows as the comment does, for
/// markup that no text ends and for markup inside code that has an end.
#[test]
fn malformed_markup_is_read_a_bounded_number_of_times() {
    let pieces = [
        "<a ",
        "<pre ",
        "<pre>",
        "<code>",
        "</",
        "</pre",
        "<!--",
        "<!-- ",
        "-->",
        "{@",
        "{@code ",
        "{@a",
        "{@link A(",
        "{@return ",
        "{",
        "}",
        "&",
        "&lt",
        "`",
        "`` ` ",
        "``` ",
        "[",
        "[a`",
        "\\`",
        "\n@x ",
        "\n * <pre>\n * @x",
    ];
    for piece in pieces {
        let many = piece.repeat(2_000);
        let closed = piece.repeat(2_000) + &"}".repeat(2_000);
        for text in [
            many.clone(),
            closed,
            format!("<pre>{many}</pre>"),
            format!("<code>{many}</code> <"),
            format!("@return <pre>{many}</pre> {many}"),
            format!("{{@link A {many}}} {many}"),
        ] {
            for language in [Language::Java, Language::Kotlin] {
                super::regions::work::taken();
                shown(language, &format!("/**\n * {text}\n */"));
                let read = super::regions::work::taken();
                assert!(
                    read <= 12 * text.len(),
                    "{piece:?} in {language:?}: {read} of {}",
                    text.len()
                );
            }
        }
    }
}
