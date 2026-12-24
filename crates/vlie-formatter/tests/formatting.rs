// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Integration tests for Java and Kotlin formatting, lossless comment
//! attachment (`REQ-1421`, `REQ-8203`), verbatim `ERROR`/literal preservation
//! (`REQ-1422`), range formatting (`REQ-1424`, `REQ-8206`), line indentation
//! (`REQ-9860`), and idempotency (`REQ-1420`).

use text_size::{TextRange, TextSize};
use vlie_common::{Language, SyntaxKind};
use vlie_formatter::comments::Comments;
use vlie_formatter::{FormatOptions, IndentStyle, format_range, format_source, line_indentation};
use vlie_parser::{ParseMode, SyntaxNode};

fn parse(source: &str, language: Language) -> SyntaxNode {
    let green = match language {
        Language::Java => vlie_parser::parse_java(source, ParseMode::Full)
            .green()
            .clone(),
        _ => vlie_parser::parse_kotlin(source, ParseMode::Full)
            .green()
            .clone(),
    };
    SyntaxNode::new_root(green)
}

fn fmt(source: &str, language: Language) -> String {
    fmt_with(source, language, &FormatOptions::default())
}

fn fmt_with(source: &str, language: Language, options: &FormatOptions) -> String {
    let first = format_source(source, language, options)
        .expect("formatting supported language succeeds")
        .code;
    let second = format_source(&first, language, options)
        .expect("second pass succeeds")
        .code;
    assert_eq!(
        first, second,
        "formatting must be idempotent (REQ-1420)\ninput:\n{source}\npass 1:\n{first}\npass 2:\n{second}"
    );
    assert_comments_preserved(source, &first, language);
    first
}

fn collect_comment_texts(source: &str, language: Language) -> Vec<String> {
    let root = parse(source, language);
    root.descendants_with_tokens()
        .filter_map(|el| el.into_token())
        .filter(|tok| {
            matches!(
                tok.kind(),
                SyntaxKind::LINE_COMMENT | SyntaxKind::BLOCK_COMMENT | SyntaxKind::DOC_COMMENT
            )
        })
        .map(|tok| tok.text().replace("\r\n", "\n"))
        .collect()
}

fn assert_comments_preserved(before: &str, after: &str, language: Language) {
    let before_comments = collect_comment_texts(before, language);
    let after_comments = collect_comment_texts(after, language);
    assert_eq!(
        before_comments, after_comments,
        "comments must never be dropped or reordered (REQ-1421)\nbefore:\n{before}\nafter:\n{after}"
    );
}

#[test]
fn formats_java_class_members_and_control_flow() {
    let input = include_str!("fixtures/Members.java");
    let expected = include_str!("fixtures/Members.java.gold");
    assert_eq!(fmt(input, Language::Java), expected);
}

#[test]
fn java_non_sealed_stays_one_modifier() {
    let input = "sealed interface A permits B{} public non-sealed class B implements A{}";
    assert_eq!(
        fmt(input, Language::Java),
        "sealed interface A permits B {}\n\npublic non-sealed class B implements A {}\n"
    );
}

#[test]
fn kotlin_destructuring_breaks_inside_its_delimiters() {
    let options = FormatOptions {
        line_width: 20,
        ..FormatOptions::default()
    };
    for (open, close) in [('[', ']'), ('(', ')')] {
        let input = format!("val {open}firstName,lastName{close}=pair");
        assert_eq!(
            fmt_with(&input, Language::Kotlin, &options),
            format!("val {open}\n    firstName,\n    lastName\n{close} = pair\n"),
            "{input}"
        );
    }
}

#[test]
fn formats_kotlin_declarations_when_and_lambdas() {
    let input = include_str!("fixtures/Declarations.kt");
    let expected = include_str!("fixtures/Declarations.kt.gold");
    assert_eq!(fmt(input, Language::Kotlin), expected);
}

/// REQ-1420, REQ-1421: realistic Java and Kotlin files format cleanly,
/// preserve every comment, and are idempotent.
#[test]
fn formats_realistic_java_and_kotlin_files_idempotently() {
    let shapes = include_str!("../../vlie-service/tests/sweep/Shapes.java");
    let model = include_str!("../../vlie-service/tests/sweep/Model.kt");

    let shapes_out = fmt(shapes, Language::Java);
    assert!(shapes_out.contains("public final class Shapes {"));
    assert!(shapes_out.contains("total: %s\n            name: %s"));

    let model_out = fmt(model, Language::Kotlin);
    assert!(model_out.contains("data class User("));
    assert!(model_out.contains("append(\"$i=${n.shout()}\")"));
}

/// REQ-8207, REQ-8211: long call chains break before each `.` / `?.` once they
/// exceed the configured line width.
#[test]
fn long_call_chains_break_before_each_dot() {
    let narrow = FormatOptions {
        indent_style: IndentStyle::Spaces,
        indent_width: 4,
        line_width: 35,
        ..FormatOptions::default()
    };

    let java =
        "class A { void f() { items.stream().filter(x -> x > 0).map(x -> x * 2).toList(); } }\n";
    let java_out = fmt_with(java, Language::Java, &narrow);
    assert!(
        java_out.contains("\n            .stream()")
            && java_out.contains("\n            .filter(")
            && java_out.contains("\n            .toList()"),
        "expected break before each dot:\n{java_out}"
    );

    let kotlin = "fun f(xs: List<Int>) {\n    xs.filter { it > 0 }?.map { it * 2 }?.sorted()\n}\n";
    let kotlin_out = fmt_with(kotlin, Language::Kotlin, &narrow);
    assert!(
        kotlin_out.contains("\n        .filter")
            && kotlin_out.contains("\n        ?.map")
            && kotlin_out.contains("\n        ?.sorted()"),
        "expected break before each `.` / `?.`:\n{kotlin_out}"
    );
}

/// REQ-1421, REQ-8203: leading, trailing end-of-line (`LineSuffix`), inline
/// block, and dangling comments in empty containers all survive in exact order.
#[test]
fn preserves_leading_trailing_inline_and_dangling_comments() {
    let java = include_str!("fixtures/Comments.java");
    assert_eq!(fmt(java, Language::Java), java);

    let root = parse(java, Language::Java);
    let comments = Comments::from_root(&root);
    let first = |kind| root.descendants().find(|node| node.kind() == kind).unwrap();
    let class = first(SyntaxKind::CLASS_DECL);
    let leading = comments.leading_comments(&class);
    assert_eq!(leading[0].text, "// file header");
    assert_eq!(leading[1].text, "/* leading block */");
    let local = first(SyntaxKind::LOCAL_VAR_DECL);
    assert_eq!(
        comments.trailing_comments(&local)[0].text,
        "// trailing on x"
    );
    let empty = first(SyntaxKind::BLOCK);
    assert_eq!(
        comments.dangling_comments(&empty)[0].text,
        "// dangling inside empty block"
    );

    let comment_only = "// only a comment\n";
    assert_eq!(fmt(comment_only, Language::Java), "// only a comment\n");
    assert_eq!(fmt(comment_only, Language::Kotlin), "// only a comment\n");
}

#[test]
fn byte_order_marks_stay_against_the_first_token_or_comment() {
    for language in [Language::Java, Language::Kotlin] {
        for prefix in ["\u{feff}", "\u{feff}// header\n"] {
            let source = format!("{prefix}class A{{}}");
            assert_eq!(fmt(&source, language), format!("{prefix}class A {{}}\n"));
        }
    }
}

#[test]
fn punctuation_moving_before_a_comment_keeps_expression_groups_flat() {
    for (language, source) in [
        (
            Language::Java,
            "class A { void f(){foo(a + b // sum\n, c); a.b().c() // last\n;} }",
        ),
        (
            Language::Kotlin,
            "fun f(){foo(a + b // sum\n, c)\na.b().c() // last\n;}",
        ),
    ] {
        let out = fmt(source, language);
        assert!(out.contains("a + b, // sum\n"), "{out}");
        assert!(out.contains("a.b().c(); // last\n"), "{out}");
    }
}

#[test]
fn comments_on_both_sides_of_a_comma_stay_separate() {
    for (language, source) in [
        (
            Language::Java,
            "class A { void f(){foo(a // first\n, // second\nb);} }",
        ),
        (Language::Kotlin, "fun f(){foo(a // first\n, // second\nb)}"),
        (
            Language::Kotlin,
            "fun f(){foo(a // first\n, /* block */ // second\nb)}",
        ),
    ] {
        let out = fmt(source, language);
        assert!(out.contains("a, // first\n"), "{out}");
        assert!(out.contains("// second\n"), "{out}");
    }
}

#[test]
fn java_operators_and_dots_keep_their_trailing_comments() {
    let source = concat!(
        "class A { void f() { int v = a + // first\nb + // next\nc; // end\n",
        "int x = ok ? // yes\na : // no\nb; a. // dot\nb(); } }"
    );
    let out = fmt(source, Language::Java);
    for expected in [
        "+ // first\n",
        "+ // next\n",
        "c; // end\n",
        "? // yes\n",
        ": // no\n",
        "a. // dot\n",
        "b();",
    ] {
        assert!(out.contains(expected), "missing {expected:?} in {out}");
    }
}

#[test]
fn kotlin_operators_and_negated_keywords_keep_their_trailing_comments() {
    let source = concat!(
        "fun f() { val a = x && // first\ny && // next\nz // end\n",
        "val b = c ?: // fallback\nd\nval e = x ! // test\nis Int\n",
        "when(x){ ! // case\nin xs -> 1 }\na?. // dot\nb() }"
    );
    let out = fmt(source, Language::Kotlin);
    for expected in [
        "&& // first\n",
        "&& // next\n",
        "z // end\n",
        "?: // fallback\n",
        "! // test\n",
        "! // case\n",
        "a?. // dot\n",
    ] {
        assert!(out.contains(expected), "missing {expected:?} in {out}");
    }
}

#[test]
fn opening_parenthesis_comments_precede_lambda_arguments() {
    for (language, source, argument) in [
        (
            Language::Java,
            "class A { void f(){run( // open\n() -> { work(); });} }",
            "() ->",
        ),
        (
            Language::Kotlin,
            "fun f(){run( // open\n{ work() })}",
            "{ work() }",
        ),
    ] {
        let out = fmt(source, language);
        let (_, rest) = out.split_once("run( // open\n").expect(&out);
        assert!(rest.trim_start().starts_with(argument), "{out}");
    }
}

#[test]
fn kotlin_expression_annotations_keep_their_parse_scope() {
    for statement in [
        "@Suppress(\"DEPRECATION\")\ni += 1",
        "@A @B\nx + y",
        "@A x + y",
    ] {
        let source = format!("fun f() {{ {statement} }}");
        let out = fmt(&source, Language::Kotlin);
        let scope = |text| {
            parse(text, Language::Kotlin)
                .descendants()
                .find(|node| node.kind() == SyntaxKind::KT_ANNOTATED_EXPR)
                .unwrap()
                .children()
                .map(|child| child.kind())
                .collect::<Vec<_>>()
        };
        assert_eq!(scope(&out), scope(&source), "{source} formatted as {out}");
        assert_eq!(
            out,
            format!(
                "fun f() {{\n    {}\n}}\n",
                statement.replace('\n', "\n    ")
            )
        );
    }
}

#[test]
fn kotlin_enum_entries_wrap_at_the_line_width() {
    let options = FormatOptions {
        line_width: 20,
        ..FormatOptions::default()
    };
    assert_eq!(
        fmt_with(
            "enum class E{FirstEntry,SecondEntry}",
            Language::Kotlin,
            &options
        ),
        "enum class E {\n    FirstEntry,\n    SecondEntry\n}\n"
    );
}

/// REQ-1422: `ERROR` subtrees and multi-line text blocks / raw strings emit
/// verbatim without corrupting internal spacing.
#[test]
fn preserves_error_nodes_and_multiline_literals_verbatim() {
    let cases = [
        (
            Language::Java,
            "class A extends   $  B   implements C{}\nclass D{void ok(){int x=1+2;}}\n",
            "B   implements C",
            "int x = 1 + 2;",
        ),
        (
            Language::Kotlin,
            "class A<T,  $  U>\nfun ok(){val x=1+2}\n",
            "$  U",
            "val x = 1 + 2",
        ),
        (
            Language::KotlinScript,
            "val a = 1   2 \t 3\nfun ok(){val x=1+2}\n",
            "2 \t 3",
            "val x = 1 + 2",
        ),
    ];
    for (language, source, region, valid) in cases {
        let root = parse(source, language);
        let comments = Comments::from_root(&root);
        // Top-level script recovery emits one `ERROR` node per token.
        let errors: Vec<_> = root
            .descendants()
            .filter(|n| n.kind() == SyntaxKind::ERROR)
            .filter_map(|n| comments.trimmed_range(&n))
            .collect();
        let span = errors.iter().copied().reduce(|a, b| a.cover(b)).unwrap();
        assert_eq!(
            &source[usize::from(span.start())..usize::from(span.end())],
            region,
            "fixture must keep its multi-token ERROR region"
        );
        let formatted = fmt(source, language);
        assert!(formatted.contains(region), "{formatted}");
        assert!(formatted.contains(valid), "{formatted}");
    }

    let text_block = concat!(
        "class T {\n",
        "    String s = \"\"\"\n",
        "        line   one\n",
        "          line   two\n",
        "        \"\"\";\n",
        "}\n",
    );
    let tb_out = fmt(text_block, Language::Java);
    assert!(tb_out.contains("        line   one\n          line   two\n        \"\"\";"));

    let kt_raw = concat!(
        "fun f() {\n",
        "    val s = \"\"\"\n",
        "        raw   text  $x\n",
        "    \"\"\"\n",
        "}\n",
    );
    let kt_out = fmt(kt_raw, Language::Kotlin);
    assert!(
        kt_out.contains("        raw   text  $x\n    \"\"\""),
        "{kt_out}"
    );
}

/// REQ-1420, REQ-1422: an error region that starts on the line of the Kotlin
/// statement before it stays there. On a line of its own it would parse as
/// another statement.
#[test]
fn an_error_after_a_kotlin_statement_stays_on_its_line() {
    for (language, source, line) in [
        (
            Language::KotlinScript,
            "val a = 1   2 \t 3\nval b=2\n",
            "val a = 1 2 \t 3\n",
        ),
        (Language::KotlinScript, "2 \t 3   4\nval b=2\n", "2 3   4\n"),
        (
            Language::Kotlin,
            "fun f(){\n  val a=1   2 \t 3\n  val b=2\n}\n",
            "    val a = 1 2 \t 3\n    val b = 2\n",
        ),
        (
            Language::Kotlin,
            "val f={\n  g()   2 \t 3\n  h()\n}\n",
            "    g() 2",
        ),
        (
            Language::Kotlin,
            "class A{\n  fun f(){}   2 \t 3\n  fun g(){}\n}\n",
            "    fun f() {} 2 \t 3\n",
        ),
    ] {
        let formatted = fmt(source, language);
        assert!(formatted.contains(line), "{source}\n{formatted}");
    }
}

/// The annotations and the `suspend` of a type stay in front of its `(`, and
/// apart from it: `@A(T) -> S` would read `(T)` as the arguments of `@A`.
#[test]
fn kotlin_type_modifiers_stay_before_the_parenthesis() {
    for source in [
        "typealias F = @A() (T)\n",
        "typealias F = @A (T) -> S\n",
        "typealias F = (@A (T) -> S)\n",
        "typealias F = @[A] (@[B] (T.() -> S).() -> S)\n",
        "typealias F = @A @B suspend () -> Unit\n",
        "val x: @A(1) (T) -> S = y\n",
        "fun f(x: @A(1) (T), y: suspend (() -> Unit), z: suspend () -> Unit): @A (T) -> S = y\n",
        "@A\n@B\nval x: @A @B (T) -> S = y\n",
    ] {
        assert_eq!(fmt(source, Language::Kotlin), source);
    }
}

/// REQ-1420: removing the space or line break between these would join them
/// into another token or a call.
#[test]
fn kotlin_code_stays_apart_where_joining_changes_it() {
    for (source, line) in [
        ("val a = 1.0..  .5\n", "val a = 1.0.. .5\n"),
        ("val a = 1  ..  5\n", "val a = 1..5\n"),
        (
            "fun f(e: Int) {\n  when (e) {\n    in f\n    () -> 1\n  }\n}\n",
            "        in f\n        ()\n",
        ),
        (
            "fun f(e: Int) {\n  when (e) {\n    f()\n    -> 1\n  }\n}\n",
            "        f() -> 1\n",
        ),
    ] {
        let formatted = fmt(source, Language::Kotlin);
        assert!(formatted.contains(line), "{source}\n{formatted}");
    }
}

/// REQ-1422: a broken header region that recovery places inside the class body
/// stays before the opening brace.
#[test]
fn broken_class_header_stays_before_the_opening_brace() {
    assert_eq!(
        fmt("class A implements B   C   D{void f(){}}", Language::Java),
        "class A implements B C   D {\n    void f() {}\n}\n"
    );
}

/// REQ-1424, REQ-8206: range formatting expands to the enclosing statement
/// boundaries and never edits statements outside that range.
#[test]
fn range_formatting_edits_only_enclosing_statement_container() {
    let java = concat!(
        "class A {\n",
        "    void f() {\n",
        "        int   first=1;\n",
        "        int   second=2+3;\n",
        "        int   third=4;\n",
        "    }\n",
        "}\n",
    );
    let start = java.find("second").unwrap();
    let end = start + "second".len();
    let range = TextRange::new(TextSize::from(start as u32), TextSize::from(end as u32));
    let root = parse(java, Language::Java);
    let edit = format_range(
        &root,
        java,
        range,
        Language::Java,
        &FormatOptions::default(),
    )
    .unwrap()
    .expect("unformatted statement should produce an edit");

    let mut patched = java.to_owned();
    patched.replace_range(std::ops::Range::<usize>::from(edit.range), &edit.new_text);

    assert!(
        patched.contains("int   first=1;"),
        "must leave earlier statement untouched:\n{patched}"
    );
    assert!(
        patched.contains("int second = 2 + 3;"),
        "must format target statement:\n{patched}"
    );
    assert!(
        patched.contains("int   third=4;"),
        "must leave later statement untouched:\n{patched}"
    );

    // Second pass over the formatted statement returns None.
    let new_start = patched.find("second").unwrap();
    let new_range = TextRange::new(
        TextSize::from(new_start as u32),
        TextSize::from((new_start + "second".len()) as u32),
    );
    let root2 = parse(&patched, Language::Java);
    assert_eq!(
        format_range(
            &root2,
            &patched,
            new_range,
            Language::Java,
            &FormatOptions::default()
        )
        .unwrap(),
        None
    );
}

#[test]
fn source_map_follows_source_order_across_deferred_comments() {
    let source = "class A { int a = 1 // first\n, b = 2 // second\n; }";
    let printed = format_source(source, Language::Java, &FormatOptions::default()).unwrap();
    assert!(
        printed
            .source_map
            .is_sorted_by_key(|entry| entry.source_offset)
    );
    for comment in ["// first", "// second"] {
        let start = source.find(comment).unwrap();
        let out = printed.code.find(comment).unwrap();
        for offset in [0, comment.len()] {
            assert!(
                printed.source_map.iter().any(|entry| {
                    usize::from(entry.source_offset) == start + offset
                        && usize::from(entry.output_offset) == out + offset
                }),
                "{comment} at {offset}"
            );
        }
    }
}

#[test]
fn range_formatting_includes_comment_printed_after_semicolon() {
    let source = "class A {\n    int a = 1 // keep me\n;\n}\n";
    let start = TextSize::try_from(source.find("a =").unwrap()).unwrap();
    let edit = format_range(
        &parse(source, Language::Java),
        source,
        TextRange::empty(start),
        Language::Java,
        &FormatOptions::default(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        &source[std::ops::Range::<usize>::from(edit.range)],
        "    int a = 1 // keep me\n;"
    );
    assert_eq!(edit.new_text, "    int a = 1; // keep me");
}

#[test]
fn range_formatting_keeps_code_after_a_moved_line_comment() {
    for (source, expected) in [
        (
            "class A {int a=1 // keep\n;}",
            "class A {int a = 1; // keep\n}",
        ),
        ("enum E {A // keep\n,B}", "enum E {A, // keep\nB}"),
    ] {
        let start = TextSize::try_from(source.find('{').unwrap() + 1).unwrap();
        let edit = format_range(
            &parse(source, Language::Java),
            source,
            TextRange::empty(start),
            Language::Java,
            &FormatOptions::default(),
        )
        .unwrap()
        .unwrap();
        let mut patched = source.to_owned();
        patched.replace_range(std::ops::Range::<usize>::from(edit.range), &edit.new_text);
        assert_eq!(patched, expected, "{source}");
    }
}

#[test]
fn range_inside_a_verbatim_template_never_copies_the_whole_string() {
    let source = "val text=\"${run { val x=1; x }}\"\n";
    let start = TextSize::try_from(source.find("x=1").unwrap()).unwrap();
    let edit = format_range(
        &parse(source, Language::Kotlin),
        source,
        TextRange::empty(start),
        Language::Kotlin,
        &FormatOptions::default(),
    )
    .unwrap();
    assert_eq!(edit, None);
}

#[test]
fn adjacent_statements_do_not_borrow_each_others_line_breaks() {
    let source = "class A{void f(){int x=1;int y=2;int z=3;}}";
    let start = TextSize::try_from(source.find("int y").unwrap()).unwrap();
    let edit = format_range(
        &parse(source, Language::Java),
        source,
        TextRange::empty(start),
        Language::Java,
        &FormatOptions::default(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        &source[std::ops::Range::<usize>::from(edit.range)],
        "int y=2;"
    );
    assert_eq!(edit.new_text, "int y = 2;");
}

#[test]
fn kotlin_block_keeps_explicit_semicolons_on_the_statement_line() {
    assert_eq!(
        fmt("fun f(){val x=1;println(x);}", Language::Kotlin),
        "fun f() {\n    val x = 1;\n    println(x);\n}\n"
    );
}

/// REQ-1424: range formatting includes leading comments attached to the target
/// statement without dropping them.
#[test]
fn range_formatting_keeps_attached_comments() {
    let kotlin = concat!(
        "fun f() {\n",
        "    val   a=1\n",
        "    // keep me\n",
        "    val   b=2+3 // end\n",
        "    val   c=4\n",
        "}\n",
    );
    let start = kotlin.find("b=2").unwrap();
    let range = TextRange::new(
        TextSize::from(start as u32),
        TextSize::from((start + 3) as u32),
    );
    let root = parse(kotlin, Language::Kotlin);
    let edit = format_range(
        &root,
        kotlin,
        range,
        Language::Kotlin,
        &FormatOptions::default(),
    )
    .unwrap()
    .expect("target property needs formatting");
    let mut patched = kotlin.to_owned();
    patched.replace_range(std::ops::Range::<usize>::from(edit.range), &edit.new_text);

    assert!(patched.contains("val   a=1"), "{patched}");
    assert!(
        patched.contains("// keep me\n    val b = 2 + 3 // end"),
        "{patched}"
    );
    assert!(patched.contains("val   c=4"), "{patched}");
}

/// REQ-9860: `line_indentation` computes target indentation for blank lines and
/// closing braces using the formatter's IR and options.
#[test]
fn line_indentation_matches_formatter_indent_for_java_and_kotlin() {
    let java = "class A {\n    void run() {\n\n        }\n}\n";
    let root = parse(java, Language::Java);
    let blank_line =
        TextSize::from((java.find("void run() {\n").unwrap() + "void run() {\n".len()) as u32);
    assert_eq!(
        line_indentation(
            &root,
            java,
            blank_line,
            Language::Java,
            &FormatOptions::default()
        )
        .as_deref(),
        Some("        ")
    );
    let close_brace = TextSize::from(java.find("        }").unwrap() as u32);
    assert_eq!(
        line_indentation(
            &root,
            java,
            close_brace,
            Language::Java,
            &FormatOptions::default()
        )
        .as_deref(),
        Some("    ")
    );

    let tabs = FormatOptions {
        indent_style: IndentStyle::Tabs,
        indent_width: 4,
        line_width: 120,
        ..FormatOptions::default()
    };
    let kotlin = "class A {\n\tfun run() {\n\n\t\t}\n}\n";
    let kt_root = parse(kotlin, Language::Kotlin);
    let kt_blank =
        TextSize::from((kotlin.find("fun run() {\n").unwrap() + "fun run() {\n".len()) as u32);
    assert_eq!(
        line_indentation(&kt_root, kotlin, kt_blank, Language::Kotlin, &tabs).as_deref(),
        Some("\t\t")
    );
}

#[test]
fn nested_prefix_operators_keep_their_token_boundaries() {
    for (language, source) in [
        (Language::Java, "class A { int a=- -x, b=+ +x, c=- --x; }"),
        (
            Language::Kotlin,
            "fun f() { val a=- -x; val b=+ +x; val c=- --x }",
        ),
    ] {
        let output = fmt(source, language);
        for expression in ["- -x", "+ +x", "- --x"] {
            assert!(output.contains(expression), "{language:?}: {output}");
        }
    }
    let output = fmt("fun f(x:Boolean)=! !x", Language::Kotlin);
    assert!(output.contains("! !x"), "{output}");
}

#[test]
fn kotlin_top_level_recovery_keeps_script_calls_together() {
    let source = "val x=1+2\nprintln(x) // first\nprintln(\"$x\")\n";
    let expected = "val x = 1 + 2\nprintln(x) // first\nprintln(\"$x\")\n";
    assert_eq!(fmt(source, Language::Kotlin), expected);
    assert_eq!(fmt(source, Language::KotlinScript), expected);
}

#[test]
fn own_line_comments_separate_tokens_even_inside_a_declaration() {
    let input = "@Deprecated\n// package note\npackage shapes;\nclass Square {}\n";
    let out = fmt(input, Language::Java);
    assert_eq!(
        out,
        "@Deprecated\n// package note\npackage shapes;\n\nclass Square {}\n"
    );
    let broken = "class A { void f() { assert @\n// note\ntrue; } }";
    let out = fmt(broken, Language::Java);
    assert!(out.contains("@\n        // note\n        true;"), "{out}");
}

#[test]
fn trailing_enum_comments_keep_the_same_layout_after_expansion() {
    let out = fmt("enum E { A, B /** last */ }", Language::Java);
    assert_eq!(out, "enum E {\n    A,\n    B /** last */\n}\n");
}

#[test]
fn kotlin_recovery_inside_a_class_keeps_string_tokens_together() {
    let input = "class A { return \"xyz\"; fun f(){val x=1} }";
    let out = fmt(input, Language::Kotlin);
    assert_eq!(
        out,
        "class A {\n    return \"xyz\";\n    fun f() {\n        val x = 1\n    }\n}\n"
    );
}

#[test]
fn unterminated_comments_keep_their_final_newline() {
    for (language, source) in [
        (Language::Java, "class A {\n/* still editing\n"),
        (Language::Kotlin, "fun f() {\n/* still editing\n"),
    ] {
        assert!(fmt(source, language).ends_with("/* still editing\n"));
        assert!(fmt(source.trim_end(), language).ends_with("/* still editing"));
    }
}

/// A 1,000-line file is formatted in every method, and formatting the result
/// again changes nothing (REQ-1420). `cargo xtask bench format` times the
/// same pass against its 100 ms budget (REQ-3902, REQ-8200).
#[test]
fn formats_every_method_of_thousand_line_java_and_kotlin_files() {
    let mut java = String::from("package perf;\n\npublic class Large {\n");
    for i in 0..165 {
        java.push_str(&format!(
            "    public int method{i}(int a, int b) {{\n        int sum = a + b + {i};\n        if (sum > 10) {{\n            return sum * 2;\n        }}\n        return sum;\n    }}\n"
        ));
    }
    java.push_str("}\n");
    assert!(
        java.lines().count() >= 1_000,
        "lines: {}",
        java.lines().count()
    );

    let mut kotlin = String::from("package perf\n\nclass Large {\n");
    for i in 0..165 {
        kotlin.push_str(&format!(
            "    fun method{i}(a: Int, b: Int): Int {{\n        val sum = a + b + {i}\n        if (sum > 10) {{\n            return sum * 2\n        }}\n        return sum\n    }}\n"
        ));
    }
    kotlin.push_str("}\n");
    assert!(
        kotlin.lines().count() >= 1_000,
        "lines: {}",
        kotlin.lines().count()
    );

    let options = FormatOptions::default();
    for (language, expected) in [(Language::Java, java), (Language::Kotlin, kotlin)] {
        // Require an edit in every method so returning the input cannot pass.
        let source = expected.replace("a + b", "a  +  b");
        let printed = format_source(&source, language, &options).unwrap();
        assert_eq!(
            printed.code, expected,
            "{language:?} must format every method"
        );
        let again = format_source(&printed.code, language, &options).unwrap();
        assert_eq!(again.code, printed.code, "{language:?} must be idempotent");
    }
}

/// `SPC-0340`: the formatter is a plain function over a CST. It has no Salsa
/// dependency and defines no tracked query, so `rowan` nodes never cross a
/// query boundary.
#[test]
fn formatter_defines_no_salsa_query() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let manifest = std::fs::read_to_string(root.join("Cargo.toml")).expect("manifest");
    assert!(
        !manifest.contains("salsa"),
        "vlie-formatter must not depend on Salsa"
    );

    let mut pending = vec![root.join("src")];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).expect("read dir") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let text = std::fs::read_to_string(&path).expect("source");
                for needle in ["salsa::tracked", "salsa::input", "salsa::interned"] {
                    assert!(!text.contains(needle), "{} uses {needle}", path.display());
                }
            }
        }
    }
}

/// A module descriptor is formatted as the file named `module-info.java`, and
/// each annotation of its declaration stays on a line of its own.
#[test]
fn an_annotated_module_descriptor_keeps_its_annotation_lines() {
    let source =
        "@A\n@Deprecated(forRemoval = true)\nopen module m {\n    requires java.base;\n}\n";
    let printed = vlie_formatter::format_source_at(
        "module-info.java",
        source,
        Language::Java,
        &FormatOptions::default(),
    )
    .expect("formatting a descriptor succeeds");
    assert_eq!(printed.code, source);
}

/// A variable-arity parameter keeps its `...` apart from its name.
#[test]
fn a_varargs_parameter_keeps_the_space_before_its_name() {
    assert_eq!(
        fmt(
            "class A {\n    void f(int... a, String ... b) {}\n}\n",
            Language::Java
        ),
        "class A {\n    void f(int... a, String... b) {}\n}\n"
    );
}
