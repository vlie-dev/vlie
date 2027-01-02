// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{TextRange, TextSize};
use vlie_hir_queries::DefKind;
use vlie_test_mocks::TestDb;

use vlie_ide_symbol_queries::spelling::*;

fn at(text: &str, needle: &str, nth: usize) -> TextSize {
    TextSize::from(text.match_indices(needle).nth(nth).unwrap().0 as u32)
}

/// REQ-9929: definition on the name at `call` leads to the symbol find
/// references counts there, and highlights mark the names find
/// references does.
fn definition_references_and_highlights_agree(
    db: &TestDb,
    file: vlie_salsa::SourceFile,
    text: &str,
    call: &str,
    name: &str,
    expected: fn(&DefKind<'_>) -> bool,
) {
    let offset = at(text, call, 0);
    let symbol = vlie_ide_symbol_queries::symbol_at(db.db(), file, offset).unwrap();
    assert!(expected(&symbol), "{call} names another kind of symbol");
    let name = TextRange::at(offset, TextSize::of(name));
    let references = vlie_ide_symbol_queries::find_references(db.db(), &symbol, false);
    assert!(
        references.iter().any(|r| r.range == name),
        "find references doesn't count {call}"
    );
    let highlighted = vlie_ide_symbol_queries::highlights(
        db.db(),
        &vlie_ide_symbol_queries::document::SyntaxDocument::File(file),
        offset,
    );
    let mut counted: Vec<TextRange> = references
        .iter()
        .filter(|r| r.file == file.file_id(db.db()))
        .map(|r| r.range)
        .chain(
            vlie_ide_symbol_queries::navigation::def_target(db.db(), &symbol)
                .filter(|t| t.file == file.file_id(db.db()))
                .map(|t| t.focus_range),
        )
        .collect();
    counted.sort_by_key(|r| r.start());
    counted.dedup();
    assert_eq!(highlighted, counted);
}

#[test]
fn java_definition_references_and_highlights_agree_on_new() {
    let text = "class Foo { Foo(int x) {} }\nclass U { Object m() { return new Foo(1); } }";
    let mut db = TestDb::new();
    let (file, _) = db.add_java(text);
    db.seal_workspace();
    definition_references_and_highlights_agree(&db, file, text, "Foo(1)", "Foo", |s| {
        matches!(s, DefKind::Constructor(_))
    });
}

#[test]
fn legacy_yield_call_spells_the_callee() {
    let text = "class A { static void yield(int x) {} void f(int yield) { yield(yield); } }";
    let mut db = TestDb::new();
    let (file, _) = db.add_java(text);
    let versions = vlie_salsa::LanguageVersions::new(
        db.db(),
        std::collections::BTreeMap::new(),
        vlie_core::TargetVersions {
            java: vlie_core::JavaVersion(11),
            ..Default::default()
        },
    );
    db.db_mut().set_language_versions(versions);
    db.seal_workspace();
    definition_references_and_highlights_agree(&db, file, text, "yield(yield)", "yield", |s| {
        matches!(s, DefKind::Function(_))
    });
    let edit = vlie_ide_rename::rename(db.db(), file, at(text, "yield(yield)", 0), "emit").unwrap();
    let mut ranges: Vec<_> = edit
        .file_edits
        .iter()
        .flat_map(|file| {
            file.edits.iter().map(|edit| {
                assert_eq!(edit.new_text, "emit");
                edit.range
            })
        })
        .collect();
    ranges.sort_by_key(|range| range.start());
    assert_eq!(
        ranges,
        [
            TextRange::at(at(text, "yield(int", 0), TextSize::of("yield")),
            TextRange::at(at(text, "yield(yield)", 0), TextSize::of("yield")),
        ]
    );
}

/// REQ-9929: a Kotlin update names the getter and the setter, so
/// definition leads to both, and find references and highlights list the
/// uses of either, a read and a plain write included.
#[test]
fn an_update_of_a_java_property_names_both_accessors() {
    let java = "package p;\npublic class J { public int getSize() { return 0; } public void setSize(int s) {} }";
    let kotlin = "package q\nimport p.J\nfun f(j: J) { j.size++; j.size += 1; --j.size; j.size = 2; j.size }";
    let mut db = TestDb::new();
    let (java_file, java_id) = db.add_file_at("src/p/J.java", java, vlie_salsa::Language::Java);
    let (file, _) = db.add_file_at("src/q/F.kt", kotlin, vlie_salsa::Language::Kotlin);
    db.seal_workspace();
    let db = db.db();
    let accessors: Vec<DefKind<'_>> = ["getSize", "setSize"]
        .map(|name| vlie_ide_symbol_queries::symbol_at(db, java_file, at(java, name, 0)).unwrap())
        .into();
    let uses: Vec<TextRange> = (0..5)
        .map(|nth| TextRange::at(at(kotlin, "size", nth), TextSize::of("size")))
        .collect();
    // The names each accessor is used by: the getter's leave out the
    // plain write and the setter's the read.
    let of = [
        (&accessors[0], [&uses[..3], &uses[4..]].concat()),
        (&accessors[1], uses[..4].to_vec()),
    ];
    for (accessor, expected) in &of {
        let found: Vec<TextRange> = vlie_ide_symbol_queries::find_references(db, accessor, false)
            .iter()
            .map(|r| r.range)
            .collect();
        assert_eq!(found, *expected);
    }
    let document = vlie_ide_symbol_queries::document::SyntaxDocument::File(file);
    for update in &uses[..3] {
        assert!(vlie_ide_symbol_queries::symbols_at(db, file, update.start()) == accessors);
        let declared: Vec<TextSize> =
            vlie_ide_navigation_targets::navigation_ext::definition(db, file, update.start())
                .into_iter()
                .map(|to| match to {
                    vlie_ide_symbol_queries::Destination::Workspace(t) if t.file == java_id => {
                        t.focus_range.start()
                    }
                    to => panic!("{to:?}"),
                })
                .collect();
        assert_eq!(declared, [at(java, "getSize", 0), at(java, "setSize", 0)]);
        assert_eq!(
            vlie_ide_symbol_queries::highlights(db, &document, update.start()),
            uses
        );
        let mut found = Vec::new();
        let view = vlie_ide_symbol_queries::navigation::symbol_view(db, file);
        vlie_ide_symbol_queries::find_references_by_file_in(
            db,
            view,
            &accessors,
            true,
            &mut |batch| {
                found.extend(batch.iter().map(|r| r.range));
            },
        );
        assert_eq!(found.len(), uses.len() + 2, "each use once: {found:?}");
    }
    assert!(vlie_ide_symbol_queries::symbols_at(db, file, uses[3].start()) == accessors[1..]);
    assert!(vlie_ide_symbol_queries::symbols_at(db, file, uses[4].start()) == accessors[..1]);
}

#[test]
fn kotlin_definition_references_and_highlights_agree_on_a_call() {
    let text =
        "package p\nclass Foo {\n  fun count(x: Int) = x\n  fun m() = count(1) + count(2)\n}";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("/w/p/Foo.kt", text, vlie_salsa::Language::Kotlin);
    db.seal_workspace();
    definition_references_and_highlights_agree(&db, file, text, "count(1)", "count", |s| {
        matches!(s, DefKind::Function(_))
    });
}

/// REQ-9916: a JVM name renames to the new name's accessor, a pinned
/// one keeps its text, and a Java getter Kotlin reads as a property
/// can't become a name that isn't a getter.
#[test]
fn spellings_rename_each_way_a_symbol_is_spelled() {
    let kotlin = "package p\nclass Box { var size: Int = 0 }";
    let (db, file) = TestDb::single_kotlin(kotlin);
    let size = vlie_ide_symbol_queries::symbol_at(db.db(), file, at(kotlin, "size", 0)).unwrap();
    let spellings = Spellings::of(db.db(), &size).unwrap();
    assert_eq!(
        spellings.after("getSize", UseSite::Java, "count"),
        Ok(Some("getCount".into()))
    );
    assert_eq!(
        spellings.after("size", UseSite::KotlinProperty, "count"),
        Ok(Some("count".into()))
    );
    let java = "class J { int getName() { return 0; } boolean isOpen() { return true; } }";
    let (db, file) = TestDb::single_java(java);
    let getter = vlie_ide_symbol_queries::symbol_at(db.db(), file, at(java, "getName", 0)).unwrap();
    let spellings = Spellings::of(db.db(), &getter).unwrap();
    assert!(spellings.spells("name"));
    assert_eq!(
        spellings.after("name", UseSite::KotlinProperty, "getTitle"),
        Ok(Some("title".into()))
    );
    assert_eq!(
        spellings.after("`name`", UseSite::KotlinProperty, "getTitle"),
        Ok(Some("title".into()))
    );
    assert!(spellings.names_property("`name`"));
    for not_a_getter in ["title", "setTitle"] {
        assert!(
            spellings
                .after("name", UseSite::KotlinProperty, not_a_getter)
                .is_err(),
            "{not_a_getter}"
        );
    }
    // A setter is written as the property of either getter it pairs with.
    let java = "class J { void setOpen(boolean b) {} }";
    let (db, file) = TestDb::single_java(java);
    let setter = vlie_ide_symbol_queries::symbol_at(db.db(), file, at(java, "setOpen", 0)).unwrap();
    let spellings = Spellings::of(db.db(), &setter).unwrap();
    for (spelled, renamed) in [("open", "shut"), ("isOpen", "isShut")] {
        assert_eq!(
            spellings.after(spelled, UseSite::KotlinProperty, "setShut"),
            Ok(Some(renamed.into()))
        );
        for not_a_setter in ["shut", "getShut"] {
            assert!(
                spellings
                    .after(spelled, UseSite::KotlinProperty, not_a_setter)
                    .is_err(),
                "{not_a_setter}"
            );
        }
    }
    let java = "class J { int getName() { return 0; } boolean isOpen() { return true; } }";
    let (db, file) = TestDb::single_java(java);
    let is_getter =
        vlie_ide_symbol_queries::symbol_at(db.db(), file, at(java, "isOpen", 0)).unwrap();
    let spellings = Spellings::of(db.db(), &is_getter).unwrap();
    assert!(
        spellings
            .after("isOpen", UseSite::KotlinProperty, "fetch")
            .is_err()
    );
    assert_eq!(
        spellings.after("isOpen", UseSite::Kotlin, "fetch"),
        Ok(Some("fetch".into()))
    );
}

/// A Kotlin name is a property read unless it's a call's callee or a
/// callable reference.
#[test]
fn a_kotlin_use_site_tells_a_read_from_a_call() {
    let text = "package p\nfun f(j: J) { j.isOpen; j.isOpen(); j?.isOpen; isOpen; j::isOpen }";
    use vlie_parse_queries::AstNode;
    let parse = vlie_parse_queries::parse_kotlin(text, vlie_parse_queries::ParseMode::Full);
    let root = parse.tree().syntax().clone();
    let sites: Vec<UseSite> = root
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| t.text() == "isOpen")
        .map(|t| UseSite::of(&t, vlie_salsa::Language::Kotlin))
        .collect();
    assert_eq!(
        sites,
        [
            UseSite::KotlinProperty,
            UseSite::Kotlin,
            UseSite::KotlinProperty,
            UseSite::KotlinProperty,
            UseSite::Kotlin,
        ]
    );
}
