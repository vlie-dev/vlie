// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Import declarations and where each is written.

use vlie_core::Language;
use vlie_item_tree::{ImportItem, ImportSpan, Name, extract_import_spans};

use super::{root, tree_of};

fn path(segments: &[Name]) -> String {
    segments
        .iter()
        .map(Name::as_str)
        .collect::<Vec<_>>()
        .join(".")
}

fn import(item: &ImportItem) -> String {
    match item {
        ImportItem::Named { path: p, alias } => {
            assert!(alias.is_none(), "Java has no import alias: {item:?}");
            path(p)
        }
        ImportItem::Star { path: p } => format!("{}.*", path(p)),
        ImportItem::StaticNamed {
            path: p,
            member,
            alias,
        } => {
            assert!(alias.is_none(), "Java has no import alias: {item:?}");
            format!("static {}#{}", path(p), member.as_str())
        }
        ImportItem::StaticStar { path: p } => format!("static {}.*", path(p)),
        ImportItem::Module { name } => format!("module {}", path(name)),
    }
}

/// Each import of `text` with its span; both readers must agree.
fn imports(text: &str) -> Vec<(String, ImportSpan)> {
    let root = root(text);
    let items = tree_of(&root).imports;
    let spans = extract_import_spans(&root, Language::Java);
    assert_eq!(items.len(), spans.len(), "{text}: {items:?}");
    items.iter().map(import).zip(spans).collect()
}

fn names(text: &str) -> Vec<String> {
    imports(text).into_iter().map(|(name, _)| name).collect()
}

#[test]
fn each_form_of_import_keeps_its_path() {
    for (text, expected) in [
        ("import a.B;", "a.B"),
        ("import a.b.C;", "a.b.C"),
        ("import a.*;", "a.*"),
        ("import a.b.C.*;", "a.b.C.*"),
        ("import static a.B.m;", "static a.B#m"),
        ("import static a.b.C.*;", "static a.b.C.*"),
        ("import static a.*;", "static a.*"),
        ("import module m;", "module m"),
        ("import module java.base;", "module java.base"),
        ("import a /* c */ . b\n . C;", "a.b.C"),
        // `module` before a `.` is a package.
        ("import module.C;", "module.C"),
        ("import module.*;", "module.*"),
        ("import module module;", "module module"),
    ] {
        assert_eq!(names(text), [expected], "{text}");
    }
}

#[test]
fn an_import_whose_name_cannot_be_read_declares_nothing() {
    for text in [
        "import;",
        "import a;",
        "import static a;",
        "import *;",
        "import a.;",
        "import a.b.;",
        "import a..b;",
        "import .a.b;",
        "import static;",
        "import a @B;",
        "import a.class;",
        "import a.b.class;",
        "import module;",
        "import module java.;",
        // javac 27 reports only the missing identifier of these two.
        "import module java.base.;",
        "import module java.base.*;",
    ] {
        assert_eq!(names(text), [""; 0], "{text}");
    }
}

#[test]
fn a_fault_after_the_name_keeps_the_import() {
    for (text, expected) in [
        ("import a.B", "a.B"),
        ("import a.B C;", "a.B"),
        ("import a.B @C;", "a.B"),
        ("import a.*.b;", "a.*"),
        ("import a.B as C;", "a.B"),
        ("import static a.B.m n;", "static a.B#m"),
        ("import module a.b c;", "module a.b"),
        // Two dots are one bad token (JLS 3.11), which ends the name.
        ("import a.B..c;", "a.B"),
        ("import module a..b;", "module a"),
    ] {
        assert_eq!(names(text), [expected], "{text}");
    }
}

#[test]
fn an_unread_import_leaves_the_others_paired_with_their_spans() {
    let text = "import a.B;\nimport x.;\nimport module m.;\nimport static c.D.e;\nimport y;\nimport f.*;\nclass C {}";
    let found = imports(text);
    let written: Vec<(&str, &str)> = found
        .iter()
        .map(|(name, span)| (&name[..], text[span.span].trim_start()))
        .collect();
    assert_eq!(
        written,
        [
            ("a.B", "import a.B;"),
            ("static c.D#e", "import static c.D.e;"),
            ("f.*", "import f.*;"),
        ]
    );
}

#[test]
fn a_selector_is_the_dot_before_each_later_name() {
    // `selected_at` of a single-type import is the last of them, and the
    // start of every other import.
    for (text, selectors, at_last) in [
        ("import a.B;", &[".B"][..], true),
        ("import a.b.C;", &[".b", ".C"], true),
        ("import a.*;", &[], false),
        ("import a.b.*;", &[".b"], false),
        ("import static a.b.m;", &[".b", ".m"], false),
        ("import static a.B.*;", &[".B"], false),
        ("import module a.b;", &[], false),
    ] {
        let found = imports(text);
        let [(_, span)] = &found[..] else {
            panic!("one import in {text}: {found:?}");
        };
        let dots: Vec<&str> = span
            .selectors
            .iter()
            .map(|dot| &text[usize::from(*dot)..][..2])
            .collect();
        assert_eq!(dots, selectors, "{text}");
        let expected = match span.selectors.last() {
            Some(last) if at_last => *last,
            _ => span.span.start(),
        };
        assert_eq!(span.selected_at, expected, "{text}");
    }
}

#[test]
fn another_language_has_no_java_imports() {
    let root = root("import a.B;\nimport module m;");
    for language in [Language::Kotlin, Language::Groovy, Language::Unknown] {
        assert!(
            extract_import_spans(&root, language).is_empty(),
            "{language:?}"
        );
    }
}
