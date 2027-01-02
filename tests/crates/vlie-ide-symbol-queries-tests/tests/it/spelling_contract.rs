// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use vlie_ide_symbol_queries::spelling::*;
use vlie_test_mocks::TestDb;

fn at(text: &str, needle: &str, nth: usize) -> TextSize {
    TextSize::of(&text[..text.match_indices(needle).nth(nth).unwrap().0])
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

#[test]
fn pinned_jvm_names_and_object_instance_spellings_do_not_change_on_source_rename() {
    let source = "@JvmName(\"fixed\") fun original() {}\n@get:JvmName(\"fixedGet\") @set:JvmName(\"fixedSet\") var count: Int=0\nobject Singleton";
    let (db, file) = TestDb::single_kotlin(source);
    let db = db.db();
    let spellings = |name| {
        let symbol = vlie_ide_symbol_queries::symbol_at(db, file, at(source, name, 0)).unwrap();
        Spellings::of(db, &symbol).unwrap()
    };
    let function = spellings("original");
    assert_eq!(function.own(), "original");
    assert_eq!(function.names(), ["original", "fixed"]);
    assert!(function.spells("`original`"));
    assert_eq!(function.after("fixed", UseSite::Java, "renamed"), Ok(None));
    assert_eq!(
        function.after("original", UseSite::Kotlin, "renamed"),
        Ok(Some("renamed".into()))
    );
    let property = spellings("count");
    for pinned in ["fixedGet", "fixedSet"] {
        assert!(property.spells(pinned));
        assert_eq!(property.after(pinned, UseSite::Java, "amount"), Ok(None));
    }
    assert_eq!(
        property.after("count", UseSite::KotlinProperty, "amount"),
        Ok(Some("amount".into()))
    );
    let singleton = spellings("Singleton");
    assert!(singleton.spells("INSTANCE"));
    assert_eq!(
        singleton.after("INSTANCE", UseSite::Java, "Renamed"),
        Ok(None)
    );
    assert_eq!(
        singleton.after("Singleton", UseSite::Kotlin, "Renamed"),
        Ok(Some("Renamed".into()))
    );
}
