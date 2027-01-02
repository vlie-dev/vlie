// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Edge cases and formatting invariants of `vlie_ide_source_generation::formatting`.

use rowan::{TextRange, TextSize};
use vlie_core::{IndentStyle, Language};
use vlie_ide_source_generation::formatting::{
    FormatOptions, line_ending, normalize_generated_edit, with_line_ending,
};

fn range_of(source: &str, needle: &str) -> TextRange {
    let start = source.find(needle).expect("needle in source");
    TextRange::at(
        TextSize::try_from(start).expect("start offset"),
        TextSize::of(needle),
    )
}

fn tabs(width: u8) -> FormatOptions {
    FormatOptions::new(IndentStyle::Tabs, width, 100)
}

fn spaces(width: u8) -> FormatOptions {
    FormatOptions::new(IndentStyle::Spaces, width, 100)
}

#[test]
fn empty_and_whitespace_new_text_returns_unchanged() {
    let source = "package p;\nclass A {\n    int x = 1;\n}\n";
    let range = TextRange::empty(TextSize::of("package p;\n"));
    for language in [Language::Java, Language::Kotlin, Language::KotlinScript] {
        for blank in ["", " ", "    ", "\n", "\r\n", "\t  \n\r\n"] {
            let (out_range, out_text) = normalize_generated_edit(
                source,
                range,
                blank.to_owned(),
                language,
                &FormatOptions::default(),
            );
            assert_eq!(out_range, range, "{language:?} {blank:?}");
            assert_eq!(out_text, blank, "{language:?} {blank:?}");
        }
    }
}

#[test]
fn deletion_edit_with_empty_replacement_keeps_original_range() {
    let source = "import java.util.List;\nimport java.util.Map;\nclass A {}\n";
    let range = range_of(source, "import java.util.List;\n");
    let (out_range, out_text) = normalize_generated_edit(
        source,
        range,
        String::new(),
        Language::Java,
        &FormatOptions::default(),
    );
    assert_eq!(out_range, range);
    assert_eq!(out_text, "");
}

#[test]
fn unsupported_languages_skip_formatting() {
    let source = "class A { int x = 1; }\n";
    let range = range_of(source, "int x = 1;");
    let messy = "int    x   =   2;";
    for language in [
        Language::Unknown,
        Language::Groovy,
        Language::Scala,
        Language::Clojure,
    ] {
        let (out_range, out_text) = normalize_generated_edit(
            source,
            range,
            messy.to_owned(),
            language,
            &FormatOptions::default(),
        );
        assert_eq!(out_range, range, "{language:?}");
        assert_eq!(out_text, messy, "{language:?}");
    }
}

#[test]
fn out_of_bounds_ranges_return_input_unchanged() {
    let source = "class A {}\n";
    let len = TextSize::of(source);
    let past_end = len + TextSize::from(10);
    let cases = [
        TextRange::new(len, past_end),
        TextRange::new(TextSize::from(0), past_end),
        TextRange::empty(past_end),
    ];
    for range in cases {
        let messy = "void   run()   {}".to_owned();
        let (out_range, out_text) = normalize_generated_edit(
            source,
            range,
            messy.clone(),
            Language::Java,
            &FormatOptions::default(),
        );
        assert_eq!(out_range, range);
        assert_eq!(out_text, messy);
    }
}

#[test]
fn non_utf8_char_boundary_ranges_return_input_unchanged() {
    // Each em-dash is 3 UTF-8 bytes (`\u{2014}`), so offsets inside it are not
    // valid UTF-8 char boundaries.
    let source = "// \u{2014}\nclass A {}\n";
    let dash_start = source.find('\u{2014}').expect("dash");
    let mid_byte = TextSize::try_from(dash_start + 1).expect("mid");
    let second_mid = TextSize::try_from(dash_start + 2).expect("second mid");
    let end = TextSize::of(source);

    let cases = [
        TextRange::new(mid_byte, second_mid),
        TextRange::new(mid_byte, end),
        TextRange::new(TextSize::from(0), mid_byte),
        TextRange::empty(mid_byte),
    ];
    for range in cases {
        let messy = "void   run()   {}".to_owned();
        let (out_range, out_text) = normalize_generated_edit(
            source,
            range,
            messy.clone(),
            Language::Java,
            &FormatOptions::default(),
        );
        assert_eq!(out_range, range);
        assert_eq!(out_text, messy);
    }
}

#[test]
fn already_formatted_java_edit_is_stable() {
    let source = "package p;\n\nclass A {\n}\n";
    let range = TextRange::empty(TextSize::of("package p;\n\nclass A {\n"));
    let generated = "    void run() {\n        int x = 1;\n    }\n";
    let (out_range, out_text) = normalize_generated_edit(
        source,
        range,
        generated.to_owned(),
        Language::Java,
        &spaces(4),
    );
    assert_eq!(out_range, range);
    assert_eq!(out_text, generated);
}

#[test]
fn already_formatted_kotlin_edit_is_stable() {
    let source = "package p\n\nclass A {\n}\n";
    let range = TextRange::empty(TextSize::of("package p\n\nclass A {\n"));
    let generated = "    fun run() {\n        val x = 1\n    }\n";
    let (out_range, out_text) = normalize_generated_edit(
        source,
        range,
        generated.to_owned(),
        Language::Kotlin,
        &spaces(4),
    );
    assert_eq!(out_range, range);
    assert_eq!(out_text, generated);
}

#[test]
fn already_formatted_kotlin_script_edit_is_stable() {
    let source = "import java.util.List\n\nval x = 1\n";
    let range = range_of(source, "import java.util.List");
    let generated = "import java.util.List\nimport java.util.Map";
    let (out_range, out_text) = normalize_generated_edit(
        source,
        range,
        generated.to_owned(),
        Language::KotlinScript,
        &spaces(4),
    );
    assert_eq!(out_range, range);
    assert_eq!(out_text, generated);
}

#[test]
fn crlf_in_new_text_is_preserved_in_java() {
    let source = "package p;\r\nclass A {\r\n}\r\n";
    let range = TextRange::empty(TextSize::of("package p;\r\nclass A {\r\n"));
    let generated = "void   run() {\r\nint x = 1;\r\n}\r\n";
    let (out_range, out_text) = normalize_generated_edit(
        source,
        range,
        generated.to_owned(),
        Language::Java,
        &spaces(4),
    );
    assert_eq!(out_range, range);
    assert_eq!(
        out_text,
        "    void run() {\r\n        int x = 1;\r\n    }\r\n"
    );
    assert!(!out_text.replace("\r\n", "").contains('\n'));
}

#[test]
fn crlf_in_new_text_is_preserved_even_when_source_uses_lf() {
    let source = "package p;\nclass A {\n}\n";
    let range = TextRange::empty(TextSize::of("package p;\nclass A {\n"));
    let generated = "void   run() {\r\nint x = 1;\r\n}\r\n";
    let (_, out_text) = normalize_generated_edit(
        source,
        range,
        generated.to_owned(),
        Language::Java,
        &spaces(2),
    );
    assert_eq!(out_text, "  void run() {\r\n    int x = 1;\r\n  }\r\n");
}

#[test]
fn lf_in_new_text_is_preserved_even_when_source_uses_crlf() {
    let source = "package p;\r\nclass A {\r\n}\r\n";
    let range = TextRange::empty(TextSize::of("package p;\r\nclass A {\r\n"));
    let generated = "void   run() {\nint x = 1;\n}\n";
    let (_, out_text) = normalize_generated_edit(
        source,
        range,
        generated.to_owned(),
        Language::Java,
        &spaces(2),
    );
    assert_eq!(out_text, "  void run() {\n    int x = 1;\n  }\n");
    assert!(!out_text.contains("\r\n"));
}

#[test]
fn crlf_in_new_text_is_preserved_in_kotlin_and_script() {
    let kt_source = "class A {\r\n}\r\n";
    let kt_range = TextRange::empty(TextSize::of("class A {\r\n"));
    let (_, kt_out) = normalize_generated_edit(
        kt_source,
        kt_range,
        "fun   run() {\r\nval x = 1\r\n}\r\n".to_owned(),
        Language::Kotlin,
        &spaces(4),
    );
    assert_eq!(kt_out, "    fun run() {\r\n        val x = 1\r\n    }\r\n");

    let kts_source = "import java.util.List\r\n\r\nval y = 2\r\n";
    let kts_range = range_of(kts_source, "import java.util.List");
    let (_, kts_out) = normalize_generated_edit(
        kts_source,
        kts_range,
        "import   java.util.List\r\nimport   java.util.Map".to_owned(),
        Language::KotlinScript,
        &spaces(4),
    );
    assert_eq!(kts_out, "import java.util.List\r\nimport java.util.Map");
}

#[test]
fn tab_indentation_applies_to_generated_java_members() {
    let source = "class A {\n}\n";
    let range = TextRange::empty(TextSize::of("class A {\n"));
    let generated = "void run() {\nif (true) {\nint x = 1;\n}\n}\n";
    let (_, out_text) = normalize_generated_edit(
        source,
        range,
        generated.to_owned(),
        Language::Java,
        &tabs(4),
    );
    assert_eq!(
        out_text,
        "\tvoid run() {\n\t\tif (true) {\n\t\t\tint x = 1;\n\t\t}\n\t}\n"
    );
}

#[test]
fn tab_indentation_applies_to_generated_kotlin_members() {
    let source = "class A {\n}\n";
    let range = TextRange::empty(TextSize::of("class A {\n"));
    let generated = "fun run() {\nif (true) {\nval x = 1\n}\n}\n";
    let (_, out_text) = normalize_generated_edit(
        source,
        range,
        generated.to_owned(),
        Language::Kotlin,
        &tabs(4),
    );
    assert_eq!(
        out_text,
        "\tfun run() {\n\t\tif (true) {\n\t\t\tval x = 1\n\t\t}\n\t}\n"
    );
}

#[test]
fn tab_indentation_applies_to_generated_kotlin_script_functions() {
    let source = "class A {\n}\n";
    let range = TextRange::empty(TextSize::of("class A {\n"));
    let generated = "fun run() {\nval x = 1\n}\n";
    let (_, out_text) = normalize_generated_edit(
        source,
        range,
        generated.to_owned(),
        Language::KotlinScript,
        &tabs(4),
    );
    assert_eq!(out_text, "\tfun run() {\n\t\tval x = 1\n\t}\n");
}

#[test]
fn custom_indent_widths_two_four_eight_in_java_and_kotlin() {
    let source = "class Outer {\n    class Inner {\n    }\n}\n";
    let range = TextRange::empty(TextSize::of("class Outer {\n    class Inner {\n"));
    for width in [2_u8, 4, 8] {
        let level2 = " ".repeat(usize::from(width) * 2);
        let level3 = " ".repeat(usize::from(width) * 3);

        let (_, java_out) = normalize_generated_edit(
            source,
            range,
            "void run() {\nint x = 1;\n}\n".to_owned(),
            Language::Java,
            &spaces(width),
        );
        assert_eq!(
            java_out,
            format!("{level2}void run() {{\n{level3}int x = 1;\n{level2}}}\n"),
            "Java width {width}"
        );

        let (_, kt_out) = normalize_generated_edit(
            source,
            range,
            "fun run() {\nval x = 1\n}\n".to_owned(),
            Language::Kotlin,
            &spaces(width),
        );
        assert_eq!(
            kt_out,
            format!("{level2}fun run() {{\n{level3}val x = 1\n{level2}}}\n"),
            "Kotlin width {width}"
        );
    }
}

#[test]
fn normalization_is_skipped_when_formatter_range_exceeds_patched_span() {
    // Inserting a bare parameter fragment in the middle of an unformatted line
    // forces the formatter to expand its formatting range outside the
    // replaced span; normalize_generated_edit must leave the edit untouched
    // rather than corrupting neighboring text.
    let source = "class A{void f(int a){int   x=1;}}\n";
    let at = source.find("int a").expect("param");
    let range = TextRange::empty(TextSize::try_from(at + "int a".len()).expect("offset"));
    let insert = ",   int   b".to_owned();
    let (out_range, out_text) =
        normalize_generated_edit(source, range, insert, Language::Java, &spaces(4));
    assert_eq!(out_range, range);
    // Whether the formatter stayed inside the range or expanded outside it,
    // the surrounding source must never be mutated and the returned range must
    // remain the caller's range.
    let mut applied = source.to_owned();
    applied.replace_range(std::ops::Range::<usize>::from(out_range), &out_text);
    assert!(applied.starts_with("class A{void f(int a"));
    assert!(applied.ends_with("){int   x=1;}}\n"));
}

#[test]
fn normalization_leaves_unformatted_neighbor_methods_untouched() {
    let source = "class A {\n    void   messyBefore(){int   a=1;}\n\n    void   messyAfter(){int   b=2;}\n}\n";
    let insert_at = source.find("\n    void   messyAfter").expect("between");
    let range = TextRange::empty(TextSize::try_from(insert_at + 1).expect("offset"));
    let generated = "void   inserted() {\nint   c = 3;\n}\n";
    let (out_range, out_text) = normalize_generated_edit(
        source,
        range,
        generated.to_owned(),
        Language::Java,
        &spaces(4),
    );
    assert_eq!(out_range, range);
    let mut applied = source.to_owned();
    applied.replace_range(std::ops::Range::<usize>::from(out_range), &out_text);
    assert!(applied.contains("void   messyBefore(){int   a=1;}"));
    assert!(applied.contains("void   messyAfter(){int   b=2;}"));
    assert!(applied.contains("    void inserted() {\n        int c = 3;\n    }\n"));
}

#[test]
fn normalization_handles_annotated_java_override_stub() {
    let source = "class C extends Base {\n}\n";
    let range = TextRange::empty(TextSize::of("class C extends Base {\n"));
    let generated = "@Override\npublic   String   toString() {\nreturn   super.toString();\n}\n";
    let (_, out_text) = normalize_generated_edit(
        source,
        range,
        generated.to_owned(),
        Language::Java,
        &spaces(4),
    );
    assert_eq!(
        out_text,
        "    @Override\n    public String toString() {\n        return super.toString();\n    }\n"
    );
}

#[test]
fn normalization_handles_kotlin_property_override_stub() {
    let source = "class C : Base() {\n}\n";
    let range = TextRange::empty(TextSize::of("class C : Base() {\n"));
    let generated = "override   val   size: Int\nget() = super.size\n";
    let (_, out_text) = normalize_generated_edit(
        source,
        range,
        generated.to_owned(),
        Language::Kotlin,
        &spaces(4),
    );
    assert!(
        out_text.starts_with("    override val size: Int\n"),
        "{out_text}"
    );
    assert!(out_text.contains("get() = super.size"), "{out_text}");
}

#[test]
fn normalization_preserves_multibyte_utf8_content_around_valid_range() {
    let source = "// \u{2014} header\nclass A {\n}\n";
    let range = TextRange::empty(TextSize::of("// \u{2014} header\nclass A {\n"));
    let generated = "void   run() {\nint x = 1;\n}\n";
    let (out_range, out_text) = normalize_generated_edit(
        source,
        range,
        generated.to_owned(),
        Language::Java,
        &spaces(4),
    );
    assert_eq!(out_range, range);
    assert_eq!(out_text, "    void run() {\n        int x = 1;\n    }\n");
}

#[test]
fn normalization_handles_multibyte_utf8_inside_generated_text() {
    let source = "class A {\n}\n";
    let range = TextRange::empty(TextSize::of("class A {\n"));
    let generated = "String   label() {\nreturn \"\u{00e9}\u{2014}\u{1f680}\";\n}\n";
    let (out_range, out_text) = normalize_generated_edit(
        source,
        range,
        generated.to_owned(),
        Language::Java,
        &spaces(4),
    );
    assert_eq!(out_range, range);
    assert_eq!(
        out_text,
        "    String label() {\n        return \"\u{00e9}\u{2014}\u{1f680}\";\n    }\n"
    );
}

#[test]
fn normalization_handles_kotlin_script_top_level_declaration() {
    let source = "val a = 1\n";
    let range = TextRange::empty(TextSize::of(source));
    let generated = "fun   greet(name:   String):   String {\nreturn name\n}\n";
    let (out_range, out_text) = normalize_generated_edit(
        source,
        range,
        generated.to_owned(),
        Language::KotlinScript,
        &spaces(2),
    );
    assert_eq!(out_range, range);
    assert_eq!(
        out_text,
        "fun greet(name: String): String {\n  return name\n}\n"
    );
}

#[test]
fn normalization_is_idempotent_across_languages_and_styles() {
    let cases = [
        (
            "class A {\n}\n",
            TextSize::of("class A {\n"),
            "void   f(int   a,int   b) {\nint   c = a + b;\n}\n",
            Language::Java,
        ),
        (
            "class A {\n}\n",
            TextSize::of("class A {\n"),
            "fun   f(a:   Int,b:   Int):   Int {\nreturn a + b\n}\n",
            Language::Kotlin,
        ),
        (
            "val x = 1\n",
            TextSize::of("val x = 1\n"),
            "fun   f(a:   Int) {\nval b = a\n}\n",
            Language::KotlinScript,
        ),
    ];
    let options_list = [spaces(2), spaces(4), tabs(4)];
    for (source, at, generated, language) in cases {
        let range = TextRange::empty(at);
        for options in &options_list {
            let (r1, first) =
                normalize_generated_edit(source, range, generated.to_owned(), language, options);
            let (r2, second) =
                normalize_generated_edit(source, range, first.clone(), language, options);
            assert_eq!(r1, range);
            assert_eq!(r2, range);
            assert_eq!(first, second, "{language:?} {options:?}");
        }
    }
}

#[test]
fn line_ending_and_with_line_ending_reexports_work() {
    assert_eq!(line_ending("a\nb\n"), "\n");
    assert_eq!(line_ending("a\r\nb\r\n"), "\r\n");
    assert_eq!(line_ending("single line"), "\n");

    assert_eq!(with_line_ending("a\nb\n".to_owned(), "\r\n"), "a\r\nb\r\n");
    assert_eq!(with_line_ending("a\nb\n".to_owned(), "\n"), "a\nb\n");
    assert_eq!(
        with_line_ending("a\r\nb\r\n".to_owned(), "\r\n"),
        "a\r\nb\r\n"
    );
    assert_eq!(with_line_ending("plain".to_owned(), "\r\n"), "plain");
}

#[test]
fn replacing_existing_java_import_block_with_normalized_imports() {
    let source = "package p;\n\nimport   java.util.List;\nimport   java.util.Map;\n\nclass A {}\n";
    let range = range_of(source, "import   java.util.List;\nimport   java.util.Map;");
    let generated = "import   java.util.List;\nimport   java.util.Map;\nimport   java.util.Set;";
    let (out_range, out_text) = normalize_generated_edit(
        source,
        range,
        generated.to_owned(),
        Language::Java,
        &spaces(4),
    );
    assert_eq!(out_range, range);
    assert_eq!(
        out_text,
        "import java.util.List;\nimport java.util.Map;\nimport java.util.Set;"
    );
}

#[test]
fn replacing_existing_kotlin_import_block_with_normalized_imports() {
    let source = "package p\n\nimport   java.util.List\n\nclass A\n";
    let range = range_of(source, "import   java.util.List");
    let generated = "import   java.util.List\nimport   java.util.Set";
    let (out_range, out_text) = normalize_generated_edit(
        source,
        range,
        generated.to_owned(),
        Language::Kotlin,
        &spaces(4),
    );
    assert_eq!(out_range, range);
    assert_eq!(out_text, "import java.util.List\nimport java.util.Set");
}

#[test]
fn single_line_java_field_insertion_respects_indent_style() {
    let source = "class A {\n}\n";
    let range = TextRange::empty(TextSize::of("class A {\n"));
    let generated = "private   final   int   count   =   0;\n";
    let (_, with_spaces) = normalize_generated_edit(
        source,
        range,
        generated.to_owned(),
        Language::Java,
        &spaces(4),
    );
    assert_eq!(with_spaces, "    private final int count = 0;\n");

    let (_, with_tabs) = normalize_generated_edit(
        source,
        range,
        generated.to_owned(),
        Language::Java,
        &tabs(4),
    );
    assert_eq!(with_tabs, "\tprivate final int count = 0;\n");
}

#[test]
fn single_line_kotlin_property_insertion_respects_indent_style() {
    let source = "class A {\n}\n";
    let range = TextRange::empty(TextSize::of("class A {\n"));
    let generated = "private   val   count:   Int   =   0\n";
    let (_, with_spaces) = normalize_generated_edit(
        source,
        range,
        generated.to_owned(),
        Language::Kotlin,
        &spaces(4),
    );
    assert_eq!(with_spaces, "    private val count: Int = 0\n");

    let (_, with_tabs) = normalize_generated_edit(
        source,
        range,
        generated.to_owned(),
        Language::Kotlin,
        &tabs(4),
    );
    assert_eq!(with_tabs, "\tprivate val count: Int = 0\n");
}

#[test]
fn formatting_at_eof_without_trailing_newline() {
    let source = "class A {\n}";
    let range = TextRange::empty(TextSize::of("class A {\n"));
    let generated = "void   run() {\nint x = 1;\n}\n";
    let (out_range, out_text) = normalize_generated_edit(
        source,
        range,
        generated.to_owned(),
        Language::Java,
        &spaces(4),
    );
    assert_eq!(out_range, range);
    assert_eq!(out_text, "    void run() {\n        int x = 1;\n    }\n");
}

#[test]
fn formatting_java_generic_method_with_throws_and_parameters() {
    let source = "class A {\n}\n";
    let range = TextRange::empty(TextSize::of("class A {\n"));
    let generated = "public   <T extends Comparable<T>>   T   pick(T   first,T   second)   throws   Exception {\nreturn first;\n}\n";
    let (_, out_text) = normalize_generated_edit(
        source,
        range,
        generated.to_owned(),
        Language::Java,
        &spaces(4),
    );
    assert_eq!(
        out_text,
        "    public<T extends Comparable<T>> T pick(T first, T second) throws Exception {\n        return first;\n    }\n"
    );
}

#[test]
fn formatting_kotlin_suspend_function_with_where_clause() {
    let source = "class A {\n}\n";
    let range = TextRange::empty(TextSize::of("class A {\n"));
    let generated = "override   suspend   fun   <T>   run(x:   T):   T   where   T :   CharSequence {\nreturn x\n}\n";
    let (_, out_text) = normalize_generated_edit(
        source,
        range,
        generated.to_owned(),
        Language::Kotlin,
        &spaces(4),
    );
    assert!(
        out_text.starts_with("    override suspend fun <T> run(x: T): T"),
        "{out_text}"
    );
    assert!(out_text.contains("        return x\n    }\n"), "{out_text}");
}
