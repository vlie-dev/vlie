// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Edge-case unit tests for `vlie_ide_edit::formatting` and `vlie_ide_edit::on_type`.

use std::sync::Arc;

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_ide_edit::formatting::{
    FormatError, FormatOptions, IndentStyle, format, format_range, format_ranges, format_text,
};
use vlie_ide_edit::on_type::indent_edit;
use vlie_ide_symbol_queries::archive::LibraryDocument;
use vlie_ide_symbol_queries::document::SyntaxDocument;
use vlie_salsa::TestDb;

fn range_of(source: &str, needle: &str) -> TextRange {
    let start = source
        .find(needle)
        .unwrap_or_else(|| panic!("missing {needle:?} in:\n{source}"));
    TextRange::at(TextSize::from(start as u32), TextSize::of(needle))
}

fn library_doc(language: Language, text: &str, from_source: bool) -> SyntaxDocument {
    SyntaxDocument::Library(Arc::new(LibraryDocument {
        language,
        text: Arc::from(text),
        from_source,
        binary_name: "p/Lib".into(),
        archive: "00".into(),
    }))
}

#[test]
fn format_text_formats_java_kotlin_and_kotlin_script_and_rejects_other_languages() {
    let opts = FormatOptions::default();

    let java = format_text("A.java", "class A{int x=1+2;}\n", Language::Java, &opts)
        .expect("Java formats");
    assert_eq!(java, "class A {\n    int x = 1 + 2;\n}\n");

    let kotlin = format_text("K.kt", "class K{val x=1+2}\n", Language::Kotlin, &opts)
        .expect("Kotlin formats");
    assert_eq!(kotlin, "class K {\n    val x = 1 + 2\n}\n");

    let kts = format_text(
        "build.gradle.kts",
        "val   x=1+2\nprintln(x)\n",
        Language::KotlinScript,
        &opts,
    )
    .expect("KotlinScript formats");
    assert_eq!(kts, "val x = 1 + 2\nprintln(x)\n");

    // Custom options: tabs and width 2.
    let tab_opts = FormatOptions::new(IndentStyle::Tabs, 4, 120);
    let tabbed = format_text("A.java", "class A{int x=1;}\n", Language::Java, &tab_opts)
        .expect("tabbed Java formats");
    assert_eq!(tabbed, "class A {\n\tint x = 1;\n}\n");

    let two_spaces = FormatOptions::new(IndentStyle::Spaces, 2, 120);
    let narrow = format_text("A.java", "class A{int x=1;}\n", Language::Java, &two_spaces)
        .expect("2-space Java formats");
    assert_eq!(narrow, "class A {\n  int x = 1;\n}\n");

    // Unsupported languages return FormatError::UnsupportedLanguage.
    for (path, lang) in [
        ("a.txt", Language::Unknown),
        ("a.groovy", Language::Groovy),
        ("a.scala", Language::Scala),
        ("a.clj", Language::Clojure),
    ] {
        assert_eq!(
            format_text(path, "x", lang, &opts),
            Err(FormatError::UnsupportedLanguage(lang)),
            "{lang:?}"
        );
    }
}

#[test]
fn format_and_format_range_handle_kotlin_script_and_clean_ranges() {
    let mut db = TestDb::new();
    let opts = FormatOptions::default();

    let raw_kts = "val   a=1\nval   b=2+3\n";
    let (kts, _) = db.add_file_at("script.kts", raw_kts, Language::KotlinScript);
    let doc = SyntaxDocument::File(kts);

    let whole = format(db.db(), &doc, &opts).expect("unformatted kts produces edit");
    assert_eq!(whole.new_text, "val a = 1\nval b = 2 + 3\n");

    // Already-formatted kts returns None.
    let (clean_kts, _) = db.add_file_at("clean.kts", &whole.new_text, Language::KotlinScript);
    assert_eq!(
        format(db.db(), &SyntaxDocument::File(clean_kts), &opts),
        None
    );

    // format_range on kts formats only the selected statement.
    let ranged = format_range(db.db(), &doc, range_of(raw_kts, "b=2+3"), &opts)
        .expect("dirty kts statement formats");
    let mut applied = raw_kts.to_owned();
    applied.replace_range(
        std::ops::Range::<usize>::from(ranged.range),
        &ranged.new_text,
    );
    assert!(applied.contains("val   a=1"), "{applied}");
    assert!(applied.contains("val b = 2 + 3"), "{applied}");

    // Already-formatted range returns None.
    assert_eq!(
        format_range(
            db.db(),
            &SyntaxDocument::File(clean_kts),
            range_of(&whole.new_text, "val b = 2 + 3"),
            &opts,
        ),
        None
    );
}

#[test]
fn format_ranges_handles_disjoint_overlapping_empty_kotlin_kts_and_library_docs() {
    let mut db = TestDb::new();
    let opts = FormatOptions::default();

    // Java: two disjoint dirty statements with a dirty middle statement untouched.
    let java_src = "\
class A {
    void f() {
        int   a=1;
        int   middle=2;
        int   c=3+4;
    }
}
";
    let (java_file, _) = db.add_java(java_src);
    let java_doc = SyntaxDocument::File(java_file);
    let r1 = range_of(java_src, "a=1");
    let r3 = range_of(java_src, "c=3+4");

    // Empty ranges slice produces no edits.
    assert!(format_ranges(db.db(), &java_doc, &[], &opts).is_empty());

    // Disjoint ranges produce edits in source order without touching middle.
    let edits = format_ranges(db.db(), &java_doc, &[r3, r1], &opts);
    assert!(!edits.is_empty());
    for pair in edits.windows(2) {
        assert!(pair[0].range.end() <= pair[1].range.start(), "{edits:?}");
    }
    let mut out = java_src.to_owned();
    for edit in edits.iter().rev() {
        out.replace_range(std::ops::Range::<usize>::from(edit.range), &edit.new_text);
    }
    assert!(out.contains("int a = 1;"), "{out}");
    assert!(out.contains("int   middle=2;"), "{out}");
    assert!(out.contains("int c = 3 + 4;"), "{out}");

    // Overlapping ranges on the same statement merge cleanly without overlapping edits.
    let overlap_a = range_of(java_src, "int   a");
    let overlap_b = range_of(java_src, "a=1;");
    let overlap_edits = format_ranges(db.db(), &java_doc, &[overlap_a, overlap_b], &opts);
    assert_eq!(overlap_edits.len(), 1);
    assert!(overlap_edits[0].new_text.contains("int a = 1;"));

    // Kotlin & KotlinScript format_ranges.
    let kt_src = "class K {\n    fun f() {\n        val   a=1\n        val   b=2\n    }\n}\n";
    let (kt_file, _) = db.add_kotlin(kt_src);
    let kt_edits = format_ranges(
        db.db(),
        &SyntaxDocument::File(kt_file),
        &[range_of(kt_src, "a=1"), range_of(kt_src, "b=2")],
        &opts,
    );
    assert!(!kt_edits.is_empty());

    let kts_src = "val   x=1\nval   y=2\n";
    let (kts_file, _) = db.add_file_at("s.kts", kts_src, Language::KotlinScript);
    let kts_edits = format_ranges(
        db.db(),
        &SyntaxDocument::File(kts_file),
        &[range_of(kts_src, "x=1"), range_of(kts_src, "y=2")],
        &opts,
    );
    assert!(!kts_edits.is_empty());

    // Library document always returns empty vec.
    let lib = library_doc(Language::Java, "class Lib{int x=1;}\n", false);
    assert!(format_ranges(db.db(), &lib, &[TextRange::new(0.into(), 10.into())], &opts).is_empty());
}

#[test]
fn on_type_indent_edit_returns_none_for_library_documents() {
    let db = TestDb::new();
    let opts = FormatOptions::default();

    for (lang, from_source, src) in [
        (Language::Java, false, "class Lib {\n\n}\n"),
        (
            Language::Java,
            true,
            "class Lib {\n    void f() {\n\n    }\n}\n",
        ),
        (Language::Kotlin, false, "class Lib {\n\n}\n"),
        (
            Language::Kotlin,
            true,
            "class Lib {\n    fun f() {\n\n    }\n}\n",
        ),
    ] {
        let lib = library_doc(lang, src, from_source);
        let at = TextSize::from((src.find("\n\n").unwrap() + 1) as u32);
        assert_eq!(indent_edit(db.db(), &lib, at, "\n", &opts), None);
    }
}

#[test]
fn on_type_indent_edit_respects_tabs_and_custom_and_zero_indent_width() {
    let mut db = TestDb::new();

    // Tabs on clean Java file.
    let java = "class A {\n\tvoid run() {\n\n\t}\n}\n";
    let (java_file, _) = db.add_java(java);
    let at = TextSize::from((java.find("void run() {\n").unwrap() + "void run() {\n".len()) as u32);
    let tab_opts = FormatOptions::new(IndentStyle::Tabs, 4, 120);
    assert_eq!(
        indent_edit(
            db.db(),
            &SyntaxDocument::File(java_file),
            at,
            "\n",
            &tab_opts
        ),
        Some((TextRange::empty(at), "\t\t".to_owned()))
    );

    // 2-space indent width on clean Java file.
    let java2 = "class A {\n  void run() {\n\n  }\n}\n";
    let (java2_file, _) = db.add_java(java2);
    let at2 =
        TextSize::from((java2.find("void run() {\n").unwrap() + "void run() {\n".len()) as u32);
    let two_opts = FormatOptions::new(IndentStyle::Spaces, 2, 120);
    assert_eq!(
        indent_edit(
            db.db(),
            &SyntaxDocument::File(java2_file),
            at2,
            "\n",
            &two_opts
        ),
        Some((TextRange::empty(at2), "    ".to_owned()))
    );

    // indent_width == 0 in unclosed ERROR fallback clamps to .max(1) == 1 space per level!
    let broken = "class A { void f( \n\n@@@\n";
    let (broken_file, _) = db.add_java(broken);
    let broken_at = TextSize::from((broken.find('\n').unwrap() + 1) as u32);
    let zero_opts = FormatOptions::new(IndentStyle::Spaces, 0, 120);
    let (_, indent) = indent_edit(
        db.db(),
        &SyntaxDocument::File(broken_file),
        broken_at,
        "\n",
        &zero_opts,
    )
    .expect("zero indent_width clamps to at least 1 space per open bracket");
    assert!(
        !indent.is_empty(),
        "expected non-empty indent with width 0 clamped to 1"
    );
    assert!(indent.chars().all(|c| c == ' '), "{indent:?}");
}

#[test]
fn on_type_error_fallback_counts_open_brackets_and_dedents_closers_in_java_and_kotlin() {
    let mut db = TestDb::new();
    let opts = FormatOptions::default();

    // Unclosed Java ERROR region with `{` and `(` open -> depth 2 -> 8 spaces.
    let java_err = "class A { void f(int x,\n\n@@@\n";
    let (jfile, _) = db.add_java(java_err);
    let jat = TextSize::from((java_err.find('\n').unwrap() + 1) as u32);
    let (_, j_indent) = indent_edit(db.db(), &SyntaxDocument::File(jfile), jat, "\n", &opts)
        .expect("fallback indents inside unclosed Java ERROR");
    assert_eq!(j_indent, "        ");

    // Closing `)` in unclosed Java ERROR dedents by 1 level (depth 2 -> 1 -> 4 spaces).
    let java_close_paren = "class A { void f(int x,\n        )\n";
    let (jp_file, _) = db.add_java(java_close_paren);
    let jp_at = TextSize::from((java_close_paren.find("        )").unwrap() + 8) as u32);
    let (_, jp_indent) = indent_edit(db.db(), &SyntaxDocument::File(jp_file), jp_at, "\n", &opts)
        .expect("closing paren dedents");
    assert_eq!(jp_indent, "    ");

    // Unclosed Kotlin ERROR region with `{` and `[` open -> depth 2 -> tabs `\t\t`.
    let kt_err = "fun f() { val x = a[ ;;\n\n;;\n";
    let (kfile, _) = db.add_kotlin(kt_err);
    let kat = TextSize::from((kt_err.find('\n').unwrap() + 1) as u32);
    let tab_opts = FormatOptions::new(IndentStyle::Tabs, 4, 120);
    let (_, k_indent) = indent_edit(db.db(), &SyntaxDocument::File(kfile), kat, "\n", &tab_opts)
        .expect("fallback indents inside unclosed Kotlin ERROR with tabs");
    assert_eq!(k_indent, "\t\t");

    // Closing `]` at depth 0 saturates at 0 (does not underflow).
    let depth_zero = "    ]\n";
    let (dz_file, _) = db.add_java(depth_zero);
    let dz_at = TextSize::from(4);
    let (dz_range, dz_indent) =
        indent_edit(db.db(), &SyntaxDocument::File(dz_file), dz_at, "\n", &opts)
            .expect("depth 0 dedent clears leading spaces");
    assert_eq!(dz_range, TextRange::new(0.into(), 4.into()));
    assert_eq!(dz_indent, "");
}

#[test]
fn on_type_indent_edit_handles_offset_zero_overshoot_and_non_utf8_boundaries() {
    let mut db = TestDb::new();
    let opts = FormatOptions::default();

    // offset == 0 on unindented first line -> None.
    let src = "class A {\n    int x;\n}\n";
    let (file, _) = db.add_java(src);
    assert_eq!(
        indent_edit(
            db.db(),
            &SyntaxDocument::File(file),
            TextSize::from(0),
            "\n",
            &opts
        ),
        None
    );

    // offset > text.len() clamps to text.len() without panicking.
    let overshoot = TextSize::from(src.len() as u32 + 100);
    assert_eq!(
        indent_edit(db.db(), &SyntaxDocument::File(file), overshoot, "\n", &opts),
        None
    );

    // Non-UTF8 char boundary offset returns None safely.
    let utf8_src = "class Ω {\n    int x;\n}\n";
    let (utf8_file, _) = db.add_java(utf8_src);
    // "class " is 6 bytes, 'Ω' occupies bytes 6..8, so offset 7 is mid-char.
    assert_eq!(
        indent_edit(
            db.db(),
            &SyntaxDocument::File(utf8_file),
            TextSize::from(7),
            "\n",
            &opts,
        ),
        None
    );
}

#[test]
fn on_type_doc_comment_handles_crlf_and_non_newline_triggers() {
    let mut db = TestDb::new();
    let opts = FormatOptions::default();

    // CRLF doc comment continuation in Java and Kotlin.
    for is_java in [true, false] {
        let crlf_doc = "    /** hello\r\n\r\n     */\r\n";
        let file = if is_java {
            db.add_java(crlf_doc).0
        } else {
            db.add_kotlin(crlf_doc).0
        };
        let at = TextSize::from((crlf_doc.find("hello\r\n").unwrap() + "hello\r\n".len()) as u32);
        let (range, replacement) =
            indent_edit(db.db(), &SyntaxDocument::File(file), at, "\n", &opts)
                .expect("CRLF doc comment continues with ' * '");
        assert!(range.is_empty());
        assert_eq!(replacement, "     * ");

        // Non-newline typed character inside doc comment returns None.
        assert_eq!(
            indent_edit(db.db(), &SyntaxDocument::File(file), at, ";", &opts),
            None
        );
        assert_eq!(
            indent_edit(db.db(), &SyntaxDocument::File(file), at, "}", &opts),
            None
        );
    }
}

#[test]
fn on_type_kotlin_semicolon_and_closing_brace_formatting() {
    let mut db = TestDb::new();
    let opts = FormatOptions::default();

    // Kotlin `}` first on its line dedents to match `{`.
    let kt_brace = "class K {\n    fun run() {\n        }\n}\n";
    let (kb_file, _) = db.add_kotlin(kt_brace);
    let kb_at = TextSize::from((kt_brace.find("        }").unwrap() + 9) as u32);
    let (kb_range, kb_indent) =
        indent_edit(db.db(), &SyntaxDocument::File(kb_file), kb_at, "}", &opts)
            .expect("Kotlin closing brace dedents");
    assert_eq!(&kt_brace[kb_range], "        ");
    assert_eq!(kb_indent, "    ");

    // Kotlin `}` after other text on the line returns None.
    let kt_inline = "class K { fun run() { val x = 1 } }\n";
    let (ki_file, _) = db.add_kotlin(kt_inline);
    let ki_at = TextSize::from((kt_inline.find("1 }").unwrap() + 3) as u32);
    assert_eq!(
        indent_edit(db.db(), &SyntaxDocument::File(ki_file), ki_at, "}", &opts),
        None
    );

    // Kotlin `;` re-indents statement line.
    let kt_semi = "class K {\n    fun run() {\nval x = 1;\n    }\n}\n";
    let (ks_file, _) = db.add_kotlin(kt_semi);
    let ks_at = TextSize::from((kt_semi.find("val x = 1;").unwrap() + "val x = 1;".len()) as u32);
    let (ks_range, ks_indent) =
        indent_edit(db.db(), &SyntaxDocument::File(ks_file), ks_at, ";", &opts)
            .expect("Kotlin semicolon indents statement line");
    assert!(ks_range.is_empty());
    assert_eq!(ks_indent, "        ");
}
