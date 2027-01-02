// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the checks of imports report beside the map: the range of a
//! diagnostic, a check that is turned off, a list of imports no file holds,
//! a class file that can't be read, and the facts other checks ask for.

use std::collections::{BTreeMap, BTreeSet};

use rowan::{TextRange, TextSize};
use vlie_core::FileId;
use vlie_declaration_resolution::{
    declaring_file_name, file_import_map, import_map_with, members_imported_from,
    resolution_diagnostics, static_imports, uncompletable_prefix,
};
use vlie_diagnostics::DiagnosticKind;
use vlie_item_tree::{ImportItem, Name};
use vlie_salsa::{DiagnosticsConfig, Language, TestDb};

use crate::import_map_api::{CORRUPT_CLASS, jar_with_classes, minimal_class_bytes, set_classpath};
use crate::import_support::{JAVA, java, kinds, member, singles, stars};

fn names(path: &str) -> Box<[Name]> {
    path.split('.').map(Name::new).collect()
}

fn named(path: &str, alias: Option<&str>) -> ImportItem {
    ImportItem::Named {
        path: names(path),
        alias: alias.map(Name::new),
    }
}

/// Each diagnostic covers its whole import, also where an earlier line has
/// characters of several bytes.
#[test]
fn a_diagnostic_covers_the_import_it_is_about() {
    for (java_file, text, covered) in [
        (
            true,
            "package u; // \u{e9}\u{1F600}\nimport p.Gone;\nimport p.Open;\n\
             import static p.Open.gone;\nimport nowhere.*;\nimport p.Color; class U {}",
            vec![
                "import p.Gone;",
                "import static p.Open.gone;",
                "import nowhere.*;",
            ],
        ),
        (
            false,
            "package u\n/* \u{e9} */ import p.Gone\nimport p.Open\nimport p as q\nclass U",
            vec!["import p.Gone", "import p as q"],
        ),
    ] {
        let mut db = TestDb::new();
        for source in JAVA {
            db.add_java(source);
        }
        let (file, _) = if java_file {
            db.add_java(text)
        } else {
            db.add_kotlin(text)
        };
        db.seal_workspace();
        let found: Vec<&str> = resolution_diagnostics(db.db(), file)
            .iter()
            .map(|diagnostic| {
                let range = diagnostic.range;
                let written = &text[usize::from(range.start())..usize::from(range.end())];
                // The range takes the comment or space before the import along.
                &written[written.find("import").expect("an import")..]
            })
            .map(str::trim_end)
            .collect();
        assert_eq!(found, covered, "{text}");
    }
}

/// A list of imports that no file holds binds what the file's own list would
/// and reports nothing.
#[test]
fn a_list_of_imports_binds_what_the_written_imports_would_without_a_report() {
    let (db, file) = java(JAVA, "package u; import p.Color; class Pub {}");
    let imports = [
        named("p.Open", None),
        named("q.Open", None),
        named("p.Gone", None),
        named("p.Sub.Pub", None),
        ImportItem::Star {
            path: names("p.Hidden"),
        },
        ImportItem::Star {
            path: names("p.Open"),
        },
        ImportItem::StaticStar {
            path: names("p.Sub"),
        },
        ImportItem::StaticStar { path: names("p") },
        ImportItem::StaticNamed {
            path: names("p.Open"),
            member: Name::new("field"),
            alias: None,
        },
        ImportItem::Module {
            name: names("no.module"),
        },
    ];
    let map = import_map_with(db.db(), file, &imports);
    assert_eq!(
        singles(db.db(), &map),
        [
            "Gone -> ?",
            "Open -> p.Open, q.Open",
            "Pub -> p.Open.Pub",
            "field -> p.Open#field",
        ]
    );
    assert_eq!(
        stars(db.db(), &map.on_demand),
        ["type p.Open", "static p.Sub", "package java.lang"]
    );
    assert_eq!(map.first_implicit, 2);
    assert_eq!(map.resolved_java_singles, [0, 1, 3, 8]);
    assert!(map.module_on_demand.is_empty());
    assert_eq!(kinds(&map.diagnostics), "");
    // The file's own map is another one.
    assert_eq!(
        singles(db.db(), &file_import_map(db.db(), file)),
        ["Color -> p.Color"]
    );

    let written = "package u; import p.Open; import q.Open; import p.Gone; class U {}";
    let (db, file) = java(JAVA, written);
    assert_eq!(
        kinds(&file_import_map(db.db(), file).diagnostics),
        "J03003 J03001"
    );
}

/// A name that two imports give to two classifiers is reported at the import
/// (K03005), so a use of it isn't reported again. Any other name that means
/// several classifiers is reported at its use.
#[test]
fn a_use_of_an_ambiguous_classifier_is_reported_unless_its_imports_conflict() {
    let mut db = TestDb::new();
    db.add_kotlin("package a\nclass Dup\nclass One\nfun Dup(x: Int) = 1\ntypealias Al = One");
    db.add_kotlin("package b\nclass Dup\nclass Al\nfun Call() = 1");
    let (file, _) = db.add_kotlin(
        "package u\nimport a.Dup\nimport b.Dup\nimport a.One\nimport a.One\n\
         import a.Al as X\nimport b.Al as X\nimport a.Dup as Both\nimport b.Call as Both",
    );
    db.seal_workspace();
    let map = file_import_map(db.db(), file);
    let range = TextRange::new(TextSize::from(3), TextSize::from(6));
    for (name, reported) in [
        ("Dup", false),
        ("X", false),
        ("One", true),
        ("Both", true),
        ("Star", true),
    ] {
        let found = map.ambiguous_classifier(name, range);
        assert_eq!(found.is_some(), reported, "{name}");
        if let Some(found) = found {
            assert_eq!(found.kind, DiagnosticKind::KOverloadResolutionAmbiguity);
            assert_eq!(found.range, range);
            assert_eq!(
                found.args.iter().map(AsRef::as_ref).collect::<Vec<&str>>(),
                [name]
            );
        }
    }
}

/// K03006 is a warning, so its check can be turned off. The errors can't.
#[test]
fn the_renamed_operator_check_follows_the_configuration() {
    for (disabled, reported) in [
        (vec![], "K03006 K03001"),
        (vec!["K03006"], "K03001"),
        (vec!["K03001"], "K03006 K03001"),
    ] {
        let mut db = TestDb::new();
        db.add_kotlin("package a\noperator fun Int.plus(other: String) = this");
        let (file, _) = db.add_kotlin("package u\nimport a.plus as minus\nimport a.gone");
        db.seal_workspace();
        let config = DiagnosticsConfig::builder(
            disabled
                .iter()
                .map(|code| (*code).to_owned())
                .collect::<BTreeSet<_>>(),
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            true,
            None,
            None,
        )
        .new(db.db());
        db.db_mut().set_diagnostics_config(config);
        assert_eq!(
            kinds(&file_import_map(db.db(), file).diagnostics),
            reported,
            "without {disabled:?}"
        );
    }
}

/// javac completes each class of an import's path. The first one whose class
/// file it can't read is the one fault of the import (J04005).
#[test]
fn a_class_file_that_cannot_be_read_is_the_one_fault_of_its_import() {
    let (_dir, jar) = jar_with_classes(&[
        ("lib/Bad.class", CORRUPT_CLASS.to_vec()),
        (
            "lib/Good.class",
            minimal_class_bytes("lib/Good", "java/lang/Object"),
        ),
    ]);
    for (import, code) in [
        ("import lib.Bad;", "J04005"),
        ("import lib.Bad.In;", "J04005"),
        ("import lib.Bad.In.Deep;", "J04005"),
        ("import lib.Bad.*;", "J04005"),
        ("import static lib.Bad.*;", "J04005"),
        // A single static import also needs its owner to be a class.
        ("import static lib.Bad.member;", "J04005 J03006"),
        ("import lib.Good;", ""),
        ("import lib.Good.*;", ""),
        ("import static lib.Good.*;", ""),
        ("import lib.*;", ""),
        ("import lib.Good.In;", "J03001"),
    ] {
        let mut db = TestDb::new();
        set_classpath(&mut db, &jar);
        let (file, _) = db.add_java(&format!("package u; {import} class U {{}}"));
        db.seal_workspace();
        let map = file_import_map(db.db(), file);
        assert_eq!(kinds(&map.diagnostics), code, "{import}");
        if code == "J04005" {
            assert_eq!(map.first_implicit, 0, "{import}");
        }
    }
}

#[test]
fn the_first_prefix_whose_class_file_cannot_be_read_is_found() {
    let (_dir, jar) = jar_with_classes(&[
        ("lib/Bad.class", CORRUPT_CLASS.to_vec()),
        (
            "lib/Good.class",
            minimal_class_bytes("lib/Good", "java/lang/Object"),
        ),
    ]);
    let mut db = TestDb::new();
    set_classpath(&mut db, &jar);
    let (_, file) = db.add_java("package lib; class Own {}");
    db.seal_workspace();
    let class = |name: &str| vlie_declaration_index::resolve_type_id(db.db(), "lib", name);
    for (prefixes, len, found) in [
        (vec![None, class("Bad")], 2, Some(2)),
        (vec![None, class("Bad")], 1, None),
        (
            vec![class("Good"), class("Own"), class("Bad"), class("Bad")],
            4,
            Some(3),
        ),
        (vec![class("Good"), class("Own"), None], 3, None),
        (vec![class("Bad")], 0, None),
    ] {
        let mut asked = Vec::new();
        let first = uncompletable_prefix(db.db(), file, len, |end| {
            asked.push(end);
            prefixes[end - 1]
        });
        assert_eq!(first, found, "{prefixes:?} up to {len}");
        let read: Vec<usize> = (1..=found.unwrap_or(len)).collect();
        assert_eq!(asked, read, "no prefix after the first is asked for");
    }
}

#[test]
fn a_file_is_named_by_the_last_segment_of_its_path() {
    let mut db = TestDb::new();
    let (_, unix) = db.add_file_at("/w/src/One.kt", "class A", Language::Kotlin);
    let (_, windows) = db.add_file_at("C:\\w\\src\\Two.kt", "class B", Language::Kotlin);
    let (_, bare) = db.add_file_at("Three.kts", "class C", Language::KotlinScript);
    db.seal_workspace();
    for (file, name) in [
        (unix, "One.kt"),
        (windows, "Two.kt"),
        (bare, "Three.kts"),
        (FileId::new(9999), ""),
    ] {
        assert_eq!(declaring_file_name(db.db(), file), name);
    }
}

/// Kotlin has no static import, so each import that goes through a class is
/// one of its members, under the name the file gives it.
#[test]
fn a_kotlin_file_lists_the_imports_that_go_through_a_class() {
    let mut db = TestDb::new();
    for source in JAVA {
        db.add_java(source);
    }
    db.add_kotlin("package a\nobject O { fun pub() = 1 }\ntypealias OA = O");
    let (file, _) = db.add_kotlin(
        "package u\nimport p.Open.over as many\nimport p.Open\nimport p.Open.*\nimport p.*\n\
         import a.O.pub\nimport a.OA.pub\nimport p.Sub.MARK\nimport Root\nimport p.Gone.x",
    );
    db.seal_workspace();
    let listed: Vec<String> = static_imports(db.db(), file)
        .into_iter()
        .map(|import| {
            let class = import.class.fqn(db.db()).display();
            match import.names {
                Some((member, name)) => {
                    format!("{class}.{} as {}", member.as_str(), name.as_str())
                }
                None => format!("{class}.*"),
            }
        })
        .collect();
    assert_eq!(
        listed,
        [
            "p.Open.over as many",
            "p.Open.*",
            "a.O.pub as pub",
            "a.O.pub as pub",
            "p.Sub.MARK as MARK",
        ]
    );
}

/// A Kotlin import of a member of a class takes what needs no instance.
#[test]
fn a_kotlin_file_imports_the_members_of_a_class_that_need_no_instance() {
    let mut db = TestDb::new();
    for source in JAVA {
        db.add_java(source);
    }
    db.add_kotlin(
        "package a\nobject O { fun pub() = 1; fun pub(a: Int) = 1; val p = 1; class N }\n\
         class C { fun inst() = 1; companion object { fun comp() = 1 } }\n\
         enum class E { ONE }",
    );
    let (file, _) = db.add_kotlin("package u\nclass U");
    db.seal_workspace();
    let from = file.file_id(db.db());
    for (package, class, name, members) in [
        ("a", "O", "pub", vec!["a.O#pub(0)", "a.O#pub(1)"]),
        ("a", "O", "p", vec!["a.O#p"]),
        // A nested class is no member that runs.
        ("a", "O", "N", vec![]),
        ("a", "O", "gone", vec![]),
        ("a", "C", "inst", vec![]),
        ("a", "C", "comp", vec![]),
        ("a", "E", "ONE", vec!["a.E#ONE"]),
        ("p", "Open", "field", vec!["p.Open#field"]),
        ("p", "Open", "instance", vec![]),
        ("p", "Sub", "MARK", vec!["p.Marks#MARK"]),
    ] {
        let class = vlie_declaration_index::resolve_type_id(db.db(), package, class).unwrap();
        let found: Vec<String> = members_imported_from(db.db(), file, class, name)
            .into_iter()
            .map(|id| member(db.db(), from, id.owner, id.index))
            .collect();
        assert_eq!(found, members, "{package} {name}");
    }
}
