// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use vlie_hir_queries::DefKind;
use vlie_ide_symbol_queries::symbol::SymbolId;
use vlie_salsa::{DeclOrigin, Language, TypeId};
use vlie_test_mocks::TestDb;

/// A source alias's serialized identity resolves to its own declaration.
#[test]
fn a_type_alias_symbol_id_selects_the_alias() {
    let text = "package q\ntypealias Side = Int\nfun use(s: Side) = s\n";
    let mut fixture = TestDb::new();
    let (file, _) = fixture.add_kotlin(text);
    fixture.seal_workspace();
    let db = fixture.db();
    let offset = TextSize::from(text.find("Side").unwrap() as u32);
    let symbol = vlie_ide_symbol_queries::symbol_at(db, file, offset).unwrap();
    assert!(matches!(symbol, DefKind::TypeAlias(_)));
    let identity = SymbolId::of(db, &symbol).unwrap();
    let serialized = serde_json::to_string(&identity).unwrap();
    let restored: SymbolId = serde_json::from_str(&serialized).unwrap();
    assert!(restored.resolve(db) == Some(symbol));
}

/// An alias's identity names a declaration, which no availability level
/// changes. A tracked query resolves identities too, so an answer that
/// followed the untracked level would be memoized for a later one.
#[test]
fn a_type_alias_symbol_id_resolves_the_same_at_every_level() {
    use vlie_salsa::AvailabilityLevel::*;

    let text = "package q\ntypealias Side = Int\n";
    let build = |level| {
        let mut fixture = TestDb::at_availability(level);
        let (file, _) = fixture.add_kotlin(text);
        fixture.seal_workspace();
        (fixture, file)
    };
    let offset = TextSize::from(text.find("Side").unwrap() as u32);
    let (indexed, file) = build(FullSemantic);
    let symbol = vlie_ide_symbol_queries::symbol_at(indexed.db(), file, offset).unwrap();
    let identity = SymbolId::of(indexed.db(), &symbol).unwrap();
    for level in [Lexical, OpenFilesParsed, FullyParsed, FullSemantic] {
        let (fixture, _) = build(level);
        assert!(
            matches!(identity.resolve(fixture.db()), Some(DefKind::TypeAlias(_))),
            "level: {level:?}"
        );
    }
}

/// A Kotlin built-in made without a class file, such as the `kotlin.Any`
/// a Kotlin type names, gets an id only where the JVM class it maps to
/// is found, so every id `of` gives resolves.
#[test]
fn a_kotlin_builtins_id_resolves_or_is_none() {
    let mut db = TestDb::new();
    db.add_kotlin("class A");
    db.seal_workspace();
    let fqn = vlie_salsa::FqName::new("kotlin".into(), Box::new(["Any".into()]));
    let any = TypeId::new(db.db(), DeclOrigin::Error, fqn);
    let id = SymbolId::of(db.db(), &DefKind::Type(any));
    assert!(
        id.as_ref().is_none_or(|id| id.resolve(db.db()).is_some()),
        "{id:?} doesn't resolve"
    );
}

fn at(text: &str, needle: &str, nth: usize) -> TextSize {
    TextSize::from(text.match_indices(needle).nth(nth).unwrap().0 as u32)
}

/// REQ-9920: two overloads of one Kotlin top-level function have two
/// ids, each resolving back to its own declaration.
#[test]
fn kotlin_top_level_overloads_have_their_own_ids() {
    let text = "package p\nfun f(a: Int): Int = a\nfun f(a: String): String = a";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("/w/p/File.kt", text, Language::Kotlin);
    db.seal_workspace();
    let first = vlie_ide_symbol_queries::symbol_at(db.db(), file, at(text, "f(", 0)).unwrap();
    let second = vlie_ide_symbol_queries::symbol_at(db.db(), file, at(text, "f(", 1)).unwrap();
    let (a, b) = (
        SymbolId::of(db.db(), &first).unwrap(),
        SymbolId::of(db.db(), &second).unwrap(),
    );
    assert_ne!(a, b);
    assert_eq!(a.key, "p/FileKt#f(I)");
    assert!(a.resolve(db.db()) == Some(first));
    assert!(b.resolve(db.db()) == Some(second));
}

/// REQ-9920: the references of one Kotlin top-level overload hold its
/// own calls, from Kotlin and Java, and none of the other overload's.
#[test]
fn references_of_a_top_level_overload_leave_out_the_other() {
    let kotlin = "package p\nclass A\nclass B\nfun f(a: A): A = a\nfun f(b: B): B = b\n\
                  fun g() { f(A()); f(B()) }";
    let java = "package q;\nclass J { void h() { p.FileKt.f(new p.A()); p.FileKt.f(new p.B()); } }";
    let mut db = TestDb::new();
    let (kt, _) = db.add_file_at("/w/p/File.kt", kotlin, Language::Kotlin);
    let (jv, _) = db.add_file_at("/w/q/J.java", java, Language::Java);
    db.seal_workspace();
    let a_overload = vlie_ide_symbol_queries::symbol_at(db.db(), kt, at(kotlin, "f(", 0)).unwrap();
    // The Kotlin call resolves to the overload its argument selects.
    let b_call = vlie_ide_symbol_queries::symbol_at(db.db(), kt, at(kotlin, "f(B()", 0));
    let b_decl = vlie_ide_symbol_queries::symbol_at(db.db(), kt, at(kotlin, "f(", 1));
    let key = |s: Option<DefKind<'_>>| s.and_then(|s| SymbolId::of(db.db(), &s));
    assert_eq!(key(b_call), key(b_decl));
    let found = vlie_ide_symbol_queries::find_references(db.db(), &a_overload, false);
    let mut got: Vec<_> = found
        .iter()
        .map(|r| (r.file, u32::from(r.range.start())))
        .collect();
    got.sort();
    let mut want = vec![
        (kt.file_id(db.db()), u32::from(at(kotlin, "f(A()", 0))),
        (jv.file_id(db.db()), u32::from(at(java, "f(new p.A", 0))),
    ];
    want.sort();
    assert_eq!(got, want);
}

/// REQ-9920: a Java member's id survives an edit above it and resolves
/// to the same declaration.
#[test]
fn a_java_member_id_survives_an_unrelated_edit() {
    let text = "package p;\nclass Box { int size; void put(int v) {} void put(Box v) {} }";
    let mut db = TestDb::new();
    let (file, _) = db.add_java(text);
    db.seal_workspace();
    let put = vlie_ide_symbol_queries::symbol_at(db.db(), file, at(text, "put", 1)).unwrap();
    let id = SymbolId::of(db.db(), &put).unwrap();
    assert_eq!(id.key, "p/Box#put(Lp/Box;)");
    let edited = format!("// a comment\n{text}");
    db.set_file_text(file, &edited);
    let again = id.resolve(db.db()).unwrap();
    assert_eq!(SymbolId::of(db.db(), &again), Some(id));
    let size = vlie_ide_symbol_queries::symbol_at(db.db(), file, at(&edited, "size", 0)).unwrap();
    let size_id = SymbolId::of(db.db(), &size).unwrap();
    assert_eq!(size_id.key, "p/Box#size");
    assert!(size_id.resolve(db.db()) == Some(size));
}

#[test]
fn body_classes_and_their_members_have_no_persistent_symbol_id() {
    use vlie_analysis::body_classes::{anonymous_at, body_class_at};
    use vlie_hir_queries::MemberId;
    use vlie_ide_symbol_queries::navigation::symbol_view;
    use vlie_item_tree::MemberItem;

    for (language, text) in [
        (
            Language::Java,
            "class Owner { void f() { class Local { void localCall() {} } Local l = new Local(); l.localCall(); Object value = new Object() { void anonCall() {} }; } }",
        ),
        (
            Language::Kotlin,
            "class Owner { fun f() { class Local { fun localCall() {} }; val l = Local(); l.localCall(); val value = object { fun anonCall() {} } } }",
        ),
    ] {
        let mut fixture = TestDb::new();
        fixture.add_java("package java.lang; public class Object {}");
        let (file, _) = fixture.add_file_lang(text, language);
        fixture.seal_workspace();
        let db = fixture.db();
        let view = symbol_view(db, file);
        let local = body_class_at(db, file, at(text, "Local", 0)).expect("local class");
        assert!(matches!(local.origin_ref(db), DeclOrigin::Local { .. }));
        let anonymous = anonymous_at(db, file, at(text, "anonCall", 0)).expect("anonymous class");
        assert!(matches!(
            anonymous.origin_ref(db),
            DeclOrigin::Anonymous { .. }
        ));
        for (owner, name) in [(local, "localCall"), (anonymous, "anonCall")] {
            let class = DefKind::Type(owner);
            let members =
                vlie_hir_queries::local_or_anon_members(db, owner).expect("body class declaration");
            let index = members.iter().position(|member| matches!(member, MemberItem::Method(function) if function.name.as_str() == name)).unwrap_or_else(|| panic!("{language:?}: missing {name}"));
            let callable = DefKind::Function(MemberId::new(owner, index as u32));
            for symbol in [class, callable] {
                assert!(SymbolId::of(db, &symbol).is_none(), "{language:?}: {name}");
                assert!(
                    SymbolId::of_in(db, view, &symbol).is_none(),
                    "{language:?}: {name}"
                );
            }
            if name == "localCall" {
                let expected = at(text, "localCall", 1);
                assert!(
                    vlie_ide_symbol_queries::find_references(db, &callable, false)
                        .iter()
                        .any(|reference| reference.range.start() == expected)
                );
            }
        }
        let named = vlie_ide_symbol_queries::symbol_at(db, file, at(text, "Owner", 0)).unwrap();
        let id = SymbolId::of(db, &named).expect("named owner has persistent identity");
        assert!(id.resolve(db) == Some(named));
    }
}
