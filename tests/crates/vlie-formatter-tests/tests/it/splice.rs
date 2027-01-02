// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Layout of the regions a tree splice changed (`REQ-8359`, `REQ-1442`): an
//! edit covers its region and nothing else, or there is none.

use text_size::{TextRange, TextSize};
use vlie_core::Language;
use vlie_formatter::splice::{SplicedRegion, format_splices, glues};
use vlie_formatter::{FormatOptions, TextEdit};
use vlie_syntax::{ParseMode, SyntaxNode};

fn language(name: &str) -> Language {
    if name.ends_with(".java") {
        Language::Java
    } else {
        Language::Kotlin
    }
}

fn parse(name: &str, source: &str) -> SyntaxNode {
    match language(name) {
        Language::Java => vlie_parser_java::parse_java_at_raw(name, source, ParseMode::Full).cst(),
        Language::Kotlin => vlie_parser_kotlin::parse_kotlin_raw(source, ParseMode::Full).cst(),
        Language::KotlinScript => {
            vlie_parser_kotlin::parse_kotlin_script_raw(source, ParseMode::Full).cst()
        }
        _ => vlie_syntax::ParseResult::empty().cst(),
    }
}

/// Lays out the text between `«` and `»` in `marked` as spliced, and returns
/// the file with the edit applied.
fn splice(name: &str, marked: &str, insertion: bool) -> Option<String> {
    let start = marked.find('«').expect("the region has a start");
    let source = marked.replacen('«', "", 1);
    let end = source.find('»').expect("the region has an end");
    let source = source.replacen('»', "", 1);
    let size = |offset| TextSize::try_from(offset).expect("test input is small");
    let region = SplicedRegion {
        range: TextRange::new(size(start), size(end)),
        insertion,
    };
    let edit = format(name, &source, region)?;
    let mut patched = source;
    patched.replace_range(std::ops::Range::<usize>::from(edit.range), &edit.new_text);
    Some(patched)
}

fn format(name: &str, source: &str, region: SplicedRegion) -> Option<TextEdit> {
    let root = parse(name, source);
    let mut edits = format_splices(
        &root,
        source,
        &[region],
        language(name),
        &FormatOptions::default(),
    )
    .expect("splicing supports the language");
    assert_eq!(edits.len(), 1);
    edits.pop().flatten()
}

/// `REQ-8359`: a replaced region gets the formatter's layout on the file's
/// indentation, and the text around it stays.
#[test]
fn a_replaced_region_is_laid_out_on_the_files_indentation() {
    assert_eq!(
        splice(
            "A.java",
            "class  A {\n  void f() {\n    «if(x){g( 1,2 );}»\n    int  y;\n  }\n}\n",
            false
        )
        .as_deref(),
        Some(
            "class  A {\n  void f() {\n    if (x) {\n        g(1, 2);\n    }\n    int  y;\n  }\n}\n"
        )
    );
}

/// `REQ-8359`: an inserted region without whitespace beside it gets the
/// separator the formatter puts there.
#[test]
fn an_inserted_region_gets_its_separators() {
    assert_eq!(
        splice("A.java", "class A {\n    int x;«int y;»\n}\n", true).as_deref(),
        Some("class A {\n    int x;\n    int y;\n}\n")
    );
}

/// `REQ-8359`: a comment that prints outside its region keeps the region from
/// having a place of its own.
#[test]
fn a_region_that_a_comment_moves_through_gives_no_edit() {
    for (name, source) in [
        ("A.java", "class A { void f() { g(a // why\n«, b»); } }"),
        ("A.kt", "fun f() { g(a // why\n«, b») }"),
    ] {
        assert_eq!(splice(name, source, false), None, "{name}: {source}");
    }
}

/// `REQ-1422`: code that prints as the source has it has no layout to take.
#[test]
fn a_region_inside_verbatim_text_gives_no_edit() {
    for (name, source) in [
        ("A.kt", "val s = \"a ${ «b+c» } d\"\n"),
        ("A.kt", "val s = \"a ${ b«» } d\"\n"),
        ("A.java", "class A extends $  «B»  C {}\n"),
        ("A.java", "class A extends B $ «» C {}\n"),
        ("A.java", "class A extends B  «»  $ C {}\n"),
    ] {
        assert_eq!(splice(name, source, false), None, "{source}");
    }
}

/// `REQ-8359`: a deletion keeps one of the two whitespace runs it brings
/// together, and a space where the tokens around it would join.
#[test]
fn a_deletion_keeps_one_run_of_whitespace() {
    for (source, expected) in [
        (
            "class A {\n    int x;\n    «»\n    int y;\n}\n",
            "class A {\n    int x;\n    int y;\n}\n",
        ),
        (
            "class A {\n    int x;\n\n    «»\n    int y;\n}\n",
            "class A {\n    int x;\n\n    int y;\n}\n",
        ),
        (
            "class A {\n    int x = - «» -y;\n}\n",
            "class A {\n    int x = - -y;\n}\n",
        ),
        (
            "class A {\n    int  «»  x;\n}\n",
            "class A {\n    int x;\n}\n",
        ),
        (
            "class A {\n\n    «»\n    int x;\n}\n",
            "class A {\n\n    int x;\n}\n",
        ),
    ] {
        assert_eq!(
            splice("A.java", source, false).as_deref(),
            Some(expected),
            "{source}"
        );
    }
}

/// `REQ-8359`: a blank line inside a region stays empty where the file's
/// indentation is deeper than the formatter's.
#[test]
fn a_blank_line_in_a_region_gets_no_indentation() {
    assert_eq!(
        splice(
            "A.java",
            "class A {\n            «void f(){a();\n\nb();}»\n}\n",
            false
        )
        .as_deref(),
        Some(
            "class A {\n            void f() {\n                a();\n\n                b();\n            }\n}\n"
        )
    );
}

/// A range outside the text or inside a character is no region.
#[test]
fn a_region_that_is_no_range_of_the_text_gives_no_edit() {
    let source = "class A { String s = \"é\"; }";
    let inside = source.find('é').unwrap() + 1;
    let end = source.len();
    for (start, end) in [
        (inside, inside),
        (inside, end),
        (0, inside),
        (end + 1, end + 1),
        (0, end + 5),
    ] {
        let range = TextRange::new(
            TextSize::try_from(start).unwrap(),
            TextSize::try_from(end).unwrap(),
        );
        for insertion in [false, true] {
            let region = SplicedRegion { range, insertion };
            assert_eq!(format("A.java", source, region), None, "{range:?}");
        }
    }
}

/// Windows line endings of the file stay in the edit.
#[test]
fn an_edit_keeps_the_files_line_endings() {
    assert_eq!(
        splice(
            "A.java",
            "class A {\r\n    «void f(){g();}»\r\n}\r\n",
            false
        )
        .as_deref(),
        Some("class A {\r\n    void f() {\r\n        g();\r\n    }\r\n}\r\n")
    );
}

#[test]
fn another_language_is_an_error() {
    let source = "class A {}";
    let root = parse("A.java", source);
    let options = FormatOptions::default();
    assert!(format_splices(&root, source, &[], Language::Scala, &options).is_err());
}

/// Two texts glue when one token would start in the first and end in the second.
/// A label's `@` belongs right after its word.
#[test]
fn texts_glue_when_they_would_read_as_one_token() {
    for (left, right, glued) in [
        ("int", "x", true),
        ("a", "1", true),
        ("-", "-x", true),
        ("a", "(b)", false),
        ("return", "@label", false),
        ("a();", ";", true),
        ("1..", "5", false),
        ("1..", "<5", true),
        ("String.", "<T>f()", false),
        ("a ", "b", false),
        ("", "b", false),
        ("a", "", false),
    ] {
        assert_eq!(glues(left, right), glued, "{left:?} {right:?}");
    }
}

#[test]
fn splice_keeps_region_order_and_an_unisolatable_region_has_its_own_none() {
    let source = "class A {\nint  x;\nint  y;\n}";
    let root = parse("A.java", source);
    let range = |needle: &str| {
        TextRange::at(
            TextSize::try_from(source.find(needle).unwrap()).unwrap(),
            TextSize::try_from(needle.len()).unwrap(),
        )
    };
    let last = range("int  y;");
    let first = range("int  x;");
    let invalid = TextRange::empty(TextSize::try_from(source.len() + 1).unwrap());
    let regions = [last, invalid, first].map(|range| SplicedRegion {
        range,
        insertion: false,
    });
    let edits = format_splices(
        &root,
        source,
        &regions,
        Language::Java,
        &FormatOptions::default(),
    )
    .unwrap();
    assert_eq!(edits.len(), 3);
    let last_edit = edits[0].as_ref().unwrap();
    assert_eq!(last_edit.range, last);
    assert_eq!(last_edit.new_text, "int y;");
    assert_eq!(edits[1], None);
    let first_edit = edits[2].as_ref().unwrap();
    assert_eq!(first_edit.range, first);
    assert_eq!(first_edit.new_text, "int x;");
}

#[test]
fn splice_gluing_distinguishes_token_seams_from_safe_punctuation() {
    for (left, right, expected) in [
        ("é", "x", true),
        ("_", "a", true),
        ("$", "\"", true),
        ("1", ".2", true),
        ("1", ".x", false),
        (".", "2", true),
        ("..", "2", false),
        ("/", "*", true),
        ("/", "/", true),
        ("*", "/", false),
        ("?", ":", true),
        ("?", ".", true),
        ("!", "=", true),
        ("!", "x", false),
        ("x", "@label", false),
        ("\\", "z", true),
        ("`", "`", true),
        ("\"", "\"", true),
        ("'", "'", true),
        ("a", ";", false),
    ] {
        assert_eq!(glues(left, right), expected, "{left:?} + {right:?}");
    }
}

#[test]
fn a_splice_deletion_at_a_file_edge_removes_only_layout_trivia() {
    for (name, marked, expected) in [
        ("A.java", " \t«»  class A{}", "class A{}"),
        ("A.kt", " \t«»  class A{}", "class A{}"),
        ("A.java", "class A{} «»  ", "class A{}"),
        ("A.kt", "class A{} «»  ", "class A{}"),
        (
            "A.java",
            "class A {int x; «»\n  int y;}",
            "class A {int x;\n  int y;}",
        ),
        (
            "A.kt",
            "class A {val x=1; «»\n  val y=2}",
            "class A {val x=1;\n  val y=2}",
        ),
    ] {
        assert_eq!(
            splice(name, marked, false).as_deref(),
            Some(expected),
            "{marked:?}"
        );
    }
}

#[test]
fn a_deletion_inside_an_ordinary_identifier_cannot_isolate_a_span() {
    for (name, source, expected) in [
        ("A.java", "class A{int ab«»cd;}", None),
        ("A.kt", "val ab«»cd=1", None),
        (
            "A.java",
            "class A{String s=\"\"\"\n  x «»\n  y\n  \"\"\";}",
            None,
        ),
        ("A.java", "class A{int «»abcd;}", Some("class A{int abcd;}")),
        ("A.kt", "val «»abcd=1", Some("val abcd=1")),
    ] {
        assert_eq!(splice(name, source, false).as_deref(), expected, "{source}");
    }
}

#[test]
fn a_spliced_region_rebases_dedented_lines_relative_to_its_first_token() {
    assert_eq!(
        splice(
            "A.java",
            "class A {\n  void f() {\n      «a();\n}\nint x;»\n}",
            false
        )
        .as_deref(),
        Some("class A {\n  void f() {\n      a();\n  }\n  int x;\n}")
    );
    assert_eq!(
        splice(
            "A.kt",
            "class A {\n  fun f() {\n      «a()\n}\nval x=1»\n}",
            false
        )
        .as_deref(),
        Some("class A {\n  fun f() {\n      a()\n  }\n  val x = 1\n}")
    );
}

#[test]
fn trivia_only_verbatim_nodes_do_not_protect_deletion_points() {
    use rowan::{GreenNode, GreenToken, NodeOrToken, SyntaxKind as RawKind};
    use vlie_syntax_kind::SyntaxKind as K;

    let token =
        |kind: K, text: &str| NodeOrToken::Token(GreenToken::new(RawKind(kind as u16), text));
    let trivia = || {
        NodeOrToken::Node(GreenNode::new(
            RawKind(K::KT_STRING_TEMPLATE_EXPR as u16),
            [token(K::WHITESPACE, "  ")],
        ))
    };
    for (children, source, expected) in [
        (
            vec![token(K::IDENT, "x"), trivia(), token(K::IDENT, "y")],
            "x  y",
            "\n",
        ),
        (vec![token(K::IDENT, "x"), trivia()], "x  ", ""),
    ] {
        let root =
            SyntaxNode::new_root(GreenNode::new(RawKind(K::KT_SOURCE_FILE as u16), children));
        let region = SplicedRegion {
            range: TextRange::empty(2.into()),
            insertion: false,
        };
        let edits = format_splices(
            &root,
            source,
            &[region],
            Language::Kotlin,
            &FormatOptions::default(),
        )
        .unwrap();
        assert_eq!(
            edits,
            vec![Some(TextEdit {
                range: TextRange::new(1.into(), 3.into()),
                new_text: expected.into(),
            })],
            "{source:?}"
        );
    }
}

#[test]
fn splice_rebases_layout_line_endings_without_changing_multiline_literal_bytes() {
    for (name, marked, expected) in [
        (
            "A.java",
            "class A {\r\n  «String  s=\"\"\"\n    a\r\n    b\n    \"\"\";»\r\n}",
            "class A {\r\n  String s = \"\"\"\n    a\r\n    b\n    \"\"\";\r\n}",
        ),
        (
            "A.kt",
            "class A {\r\n  «val  s=\"\"\"a\nb\r\nc\"\"\"»\r\n}",
            "class A {\r\n  val s = \"\"\"a\nb\r\nc\"\"\"\r\n}",
        ),
        (
            "A.java",
            "class A {\r\n  «void f(){a();\r\n\r\nb();}»\r\n}",
            "class A {\r\n  void f() {\r\n      a();\r\n\r\n      b();\r\n  }\r\n}",
        ),
    ] {
        assert_eq!(
            splice(name, marked, false).as_deref(),
            Some(expected),
            "{name}: {marked:?}"
        );
    }
}

#[test]
fn splice_copies_comments_in_printed_order_with_their_original_line_endings() {
    for (name, marked, expected) in [
        (
            "A.java",
            "class A {\r\n  «int  x=1 // keep\n;»\r\n}",
            "class A {\r\n  int x = 1; // keep\r\n}",
        ),
        (
            "A.kt",
            "class A {\r\n  «val  x=1 // keep\n;»\r\n}",
            "class A {\r\n  val x = 1; // keep\r\n}",
        ),
        (
            "A.java",
            "class A {\r\n  «/*a\nb\r\nc*/ int  x;»\r\n}",
            "class A {\r\n  /*a\nb\r\nc*/ int x;\r\n}",
        ),
    ] {
        assert_eq!(
            splice(name, marked, false).as_deref(),
            Some(expected),
            "{name}: {marked:?}"
        );
    }
}
