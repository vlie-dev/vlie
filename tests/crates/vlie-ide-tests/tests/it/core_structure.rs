// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use {
    vlie_ide_symbol_queries::document::SyntaxDocument,
    vlie_ide_symbol_queries::structure::*,
};
use vlie_core::Language;
use vlie_salsa::TestDb;

fn java(text: &str) -> (TestDb, SyntaxDocument) {
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    (db, SyntaxDocument::File(file))
}

fn offset(text: &str, needle: &str) -> TextSize {
    TextSize::from(text.find(needle).unwrap() as u32)
}

/// REQ-8752: the outline is the item tree as a tree, with each name's
/// own range.
#[test]
fn document_symbols_follow_the_item_tree() {
    let text = "class A {\n  int x, y;\n  @Deprecated void f() {}\n  enum E { ONE }\n}\n";
    let (db, file) = java(text);
    let symbols = document_symbols(db.db(), &file);
    assert_eq!(symbols.len(), 1);
    let class = &symbols[0];
    assert_eq!((class.name.as_str(), class.kind), ("A", SymbolKind::Class));
    assert_eq!(&text[class.selection_range], "A");
    let children: Vec<(&str, SymbolKind, bool)> = class
        .children
        .iter()
        .map(|s| (s.name.as_str(), s.kind, s.deprecated))
        .collect();
    assert_eq!(
        children,
        [
            ("x", SymbolKind::Field, false),
            ("y", SymbolKind::Field, false),
            ("f", SymbolKind::Method, true),
            ("E", SymbolKind::Enum, false),
        ]
    );
    assert_eq!(&text[class.children[1].selection_range], "y");
    assert_eq!(class.children[3].children[0].name, "ONE");
}

#[test]
fn document_symbols_keep_methods_after_an_open_java_body() {
    let text = "class A {\n  void a() { int x;\n  public void b() {}\n  void c() {}\n}\n";
    let (db, file) = java(text);
    let symbols = document_symbols(db.db(), &file);
    assert_eq!(symbols.len(), 1);
    let children: Vec<_> = symbols[0]
        .children
        .iter()
        .map(|symbol| {
            (
                symbol.name.as_str(),
                symbol.kind,
                &text[symbol.selection_range],
            )
        })
        .collect();
    assert_eq!(
        children,
        [
            ("a", SymbolKind::Method, "a"),
            ("b", SymbolKind::Method, "b"),
            ("c", SymbolKind::Method, "c"),
        ]
    );
}

/// BUG-0920: a member its class implies, which shares the class's own
/// location, is listed at the header parameter that declares it, or not
/// at all, never with the whole class as its range and name.
#[test]
fn implied_members_are_listed_where_they_are_declared() {
    let text = "enum E { ONE }\nrecord R(int x) { }\n";
    let (db, file) = java(text);
    let symbols = document_symbols(db.db(), &file);
    let names = |s: &Symbol| -> Vec<(String, SymbolKind)> {
        s.children
            .iter()
            .map(|c| (c.name.to_string(), c.kind))
            .collect()
    };
    assert_eq!(
        names(&symbols[0]),
        [("ONE".to_owned(), SymbolKind::EnumConstant)]
    );
    assert_eq!(names(&symbols[1]), [("x".to_owned(), SymbolKind::Field)]);
    let x = &symbols[1].children[0];
    assert_eq!(&text[x.range], "int x");
    assert_eq!(&text[x.selection_range], "x");

    let kotlin = "class P(val size: Int, step: Int) {\n  companion object {\n    fun make() = P(1, 2)\n  }\n}\n";
    let mut db = TestDb::new();
    let file = SyntaxDocument::File(db.add_file_at("P.kt", kotlin, Language::Kotlin).0);
    let symbols = document_symbols(db.db(), &file);
    let class = &symbols[0];
    let size = class.children.iter().find(|c| c.name == "size").unwrap();
    assert_eq!(&kotlin[size.range], "val size: Int");
    let companion = class
        .children
        .iter()
        .find(|c| c.name == "Companion")
        .unwrap();
    assert_eq!(&kotlin[companion.selection_range], "object");
}

/// The name each declaration of `text` is selected by, and what follows
/// it, in outline order.
fn selected(path: &str, language: Language, text: &str) -> Vec<(String, String)> {
    let mut db = TestDb::new();
    let file = SyntaxDocument::File(db.add_file_at(path, text, language).0);
    let mut out = Vec::new();
    let mut rest = document_symbols(db.db(), &file);
    rest.reverse();
    while let Some(symbol) = rest.pop() {
        let after = &text[usize::from(symbol.selection_range.end())..];
        let shown = text[symbol.selection_range].to_owned();
        assert!(symbol.range.contains_range(symbol.selection_range));
        out.push((shown, after.chars().take(2).collect()));
        rest.extend(symbol.children.into_iter().rev());
    }
    out
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    let owned = |&(a, b): &(&str, &str)| (a.to_owned(), b.to_owned());
    expected.iter().map(owned).collect()
}

/// A declaration is selected by its own name, never by a type, an
/// annotation or a type parameter of the same name before it.
#[test]
fn a_declaration_is_selected_by_its_own_name() {
    assert_eq!(
        selected(
            "A.java",
            Language::Java,
            "class A { @A A A; <T> T T() { return null; } A a, b = a; @B B() {} }"
        ),
        pairs(&[
            ("A", " {"),
            ("A", "; "),
            ("T", "()"),
            ("a", ", "),
            ("b", " ="),
            ("B", "()")
        ])
    );
    assert_eq!(
        selected(
            "a.kt",
            Language::Kotlin,
            "class K { @F fun F(): F = 1\n fun S.S() {}\n val I.I get() = 1 }"
        ),
        pairs(&[("K", " {"), ("F", "()"), ("S", "()"), ("I", " g")])
    );
}

/// A module is selected by its whole name, and a Kotlin constructor by
/// its keyword, or by the class's name when it writes none.
#[test]
fn a_module_and_a_kotlin_constructor_have_a_name() {
    assert_eq!(
        selected(
            "module-info.java",
            Language::Java,
            "@Deprecated open module a.b { requires c; }"
        ),
        pairs(&[("a.b", " {")])
    );
    assert_eq!(
        selected(
            "a.kt",
            Language::Kotlin,
            "class A(val n: Int) { constructor(a: A) : this(1) }\n\
             class B private constructor(b: B)"
        ),
        pairs(&[
            ("A", "(v"),
            ("A", "(v"),
            ("n", ": "),
            ("constructor", "(a"),
            ("B", " p"),
            ("constructor", "(b"),
        ])
    );
}

/// A declaration whose name isn't written yet has nothing to show, so
/// the ones inside it stand in its place and every name is non-empty.
#[test]
fn a_declaration_without_a_name_is_not_listed() {
    let names = |path: &str, language, text: &str| {
        let mut db = TestDb::new();
        let file = SyntaxDocument::File(db.add_file_at(path, text, language).0);
        document_symbols(db.db(), &file)
            .into_iter()
            .map(|s| (s.name.to_string(), s.children.len()))
            .collect::<Vec<_>>()
    };
    let own = |list: &[(&str, usize)]| {
        let owned = |&(name, n): &(&str, usize)| (name.to_owned(), n);
        list.iter().map(owned).collect::<Vec<_>>()
    };
    assert_eq!(
        names(
            "A.java",
            Language::Java,
            "class { int x; class { int y; } }\nclass B { void () {} int z; }"
        ),
        own(&[("x", 0), ("y", 0), ("B", 1)])
    );
    assert_eq!(
        names(
            "a.kt",
            Language::Kotlin,
            "class { val x = 1 }\nval = 1\nclass C { companion object }"
        ),
        own(&[("x", 0), ("C", 1)])
    );
}

#[test]
fn highlights_find_the_same_identifier() {
    let text = "class A { int n; int g() { return n + n; } }";
    let (db, file) = java(text);
    assert_eq!(highlights(db.db(), &file, offset(text, "n;")).len(), 3);
}

/// REQ-9851: a label is linked with its `break` and `continue` uses.
#[test]
fn a_label_links_to_its_jumps() {
    let text =
        "class A { void f() { outer: for (;;) { if (true) break outer; continue outer; } } }";
    let (db, file) = java(text);
    let ranges = linked_label_ranges(db.db(), &file, offset(text, "outer:"));
    assert_eq!(ranges.len(), 3, "{ranges:?}");
}

#[test]
fn repeated_labels_in_initializers_and_lambdas_bind_their_own_jumps() {
    let text = "class A { static { a: { break a; } a: { break a; } } Runnable r = () -> { a: { break a; } }; }";
    let (db, file) = java(text);
    let starts: Vec<_> = text.match_indices("a:").map(|(i, _)| i).collect();
    let ends: Vec<_> = text.match_indices("a;").map(|(i, _)| i).collect();
    for (start, end) in starts.into_iter().zip(ends) {
        let at = TextSize::try_from(end).unwrap();
        let found = linked_label_ranges(db.db(), &file, at);
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(usize::from(found[0].start()), start);
        assert_eq!(found[1].start(), at);
    }
    let text = "class A { init { a@ while(true) { break@a }; a@ while(true) { continue@a } } }";
    let mut db = TestDb::new();
    let file = SyntaxDocument::File(db.add_kotlin(text).0);
    let found = linked_label_ranges(db.db(), &file, offset(text, "a@"));
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found[1].start(), offset(text, "a }"));
}
