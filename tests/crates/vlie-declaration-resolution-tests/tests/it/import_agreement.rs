// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What holds for every list of imports: a class header and a body name the
//! same class through it, its order decides nothing, each import reports what
//! it does alone, an edit leads to the answer of a new file, and a list that no
//! file holds reads as the written one does. Each test takes every pair of a
//! set of imports that reach one name in different ways.

use vlie_declaration_index::KotlinApiUseSite;
use vlie_declaration_resolution::resolve::{ImportLookup, resolve_name_via_import_map};
use vlie_declaration_resolution::{
    Namespace, file_import_map, import_map_with, java_file_scope, resolve_type_ref_to_id,
    resolved_superclass,
};
use vlie_item_tree::{Name, TypeRef};
use vlie_salsa::{SourceFile, TestDb};

use crate::import_support::{JAVA, singles, stars};

const JAVA_IMPORTS: &[&str] = &[
    "import p.Open;",
    "import q.Open;",
    "import p.Open.Pub;",
    "import p.Sub.Pub;",
    "import p.Open.Pkg;",
    "import p.Hidden;",
    "import p.Gone;",
    "import p.*;",
    "import q.*;",
    "import v.*;",
    "import p.Open.*;",
    "import p.Hidden.*;",
    "import static p.Open.Pub;",
    "import static p.Amb.T;",
    "import static p.Open.field;",
    "import static p.Sub.*;",
    "import static p.Amb.*;",
    "import static p.Open.Pkg.*;",
];

const JAVA_NAMES: &[&str] = &["Open", "Pub", "Pkg", "Hidden", "T", "In", "Gone"];

const KOTLIN: &[&str] = &[
    "package a\nopen class Dup { open class In }\nopen class Only\ntypealias Al = Only\n\
     private open class Vis\nopen class String",
    "package b\nopen class Dup\nopen class Vis\nopen class Al",
];

const KOTLIN_IMPORTS: &[&str] = &[
    "import a.Dup",
    "import b.Dup",
    "import a.Dup as Other",
    "import a.Only as Dup",
    "import a.Vis",
    "import a.String",
    "import a.Al",
    "import a.Gone",
    "import a.*",
    "import b.*",
    "import a.Dup.*",
    "import a.Dup.In",
];

const KOTLIN_NAMES: &[&str] = &["Dup", "Other", "Vis", "Al", "In", "String", "Only"];

/// A file of its own package for each pair of `imports`, with a class that
/// extends each of `names`.
struct Pairs {
    db: TestDb,
    files: Vec<(usize, usize, SourceFile)>,
}

fn pairs(kotlin: bool) -> Pairs {
    let mut db = TestDb::new();
    let (imports, names) = if kotlin {
        for source in KOTLIN {
            db.add_kotlin(source);
        }
        (KOTLIN_IMPORTS, KOTLIN_NAMES)
    } else {
        for source in JAVA {
            db.add_java(source);
        }
        (JAVA_IMPORTS, JAVA_NAMES)
    };
    let mut files = Vec::new();
    for first in 0..imports.len() {
        for second in 0..imports.len() {
            let (one, two) = (imports[first], imports[second]);
            let mut text = if kotlin {
                format!("package w{first}x{second}\n{one}\n{two}\n")
            } else {
                format!("package w{first}x{second}; {one} {two} ")
            };
            for name in names {
                text.push_str(&if kotlin {
                    format!("class Of{name} : {name}()\n")
                } else {
                    format!("class Of{name} extends {name} {{}} ")
                });
            }
            let (file, _) = if kotlin {
                db.add_kotlin(&text)
            } else {
                db.add_java(&text)
            };
            files.push((first, second, file));
        }
    }
    db.seal_workspace();
    Pairs { db, files }
}

/// The class that each of `names` is in a body of `file`.
fn in_body(db: &TestDb, file: SourceFile, names: &[&str]) -> Vec<Option<String>> {
    let map = file_import_map(db.db(), file);
    names
        .iter()
        .map(|name| {
            let written = TypeRef::named([], Name::new(*name));
            resolve_type_ref_to_id(db.db(), &map, &written).map(|id| id.fqn(db.db()).display())
        })
        .collect()
}

#[test]
fn a_class_header_and_a_body_name_the_same_class() {
    for (kotlin, imports, names) in [
        (false, JAVA_IMPORTS, JAVA_NAMES),
        (true, KOTLIN_IMPORTS, KOTLIN_NAMES),
    ] {
        let Pairs { db, files } = pairs(kotlin);
        let mut named = 0;
        for &(first, second, file) in &files {
            let header: Vec<Option<String>> = names
                .iter()
                .map(|name| {
                    let package = format!("w{first}x{second}");
                    let class = vlie_declaration_index::resolve_type_id(
                        db.db(),
                        &package,
                        &format!("Of{name}"),
                    )
                    .unwrap();
                    resolved_superclass(db.db(), class).map(|id| id.fqn(db.db()).display())
                })
                .collect();
            named += header.iter().flatten().count();
            assert_eq!(
                header,
                in_body(&db, file, names),
                "{names:?} after {} {}",
                imports[first],
                imports[second]
            );
        }
        assert!(named > files.len(), "most pairs name some class: {named}");
    }
}

/// The scopes of imports are sets (JLS 6.4.1), and kotlinc's are too.
#[test]
fn the_order_of_two_imports_decides_no_class() {
    for (kotlin, imports, names) in [
        (false, JAVA_IMPORTS, JAVA_NAMES),
        (true, KOTLIN_IMPORTS, KOTLIN_NAMES),
    ] {
        let Pairs { db, files } = pairs(kotlin);
        let count = imports.len();
        for &(first, second, file) in files.iter().filter(|(first, second, _)| first < second) {
            let (_, _, swapped) = files[second * count + first];
            assert_eq!(
                in_body(&db, file, names),
                in_body(&db, swapped, names),
                "{names:?} after {} {}",
                imports[first],
                imports[second]
            );
        }
    }
}

/// The type lookup and the scope of the file are two readers of the imports.
#[test]
fn the_scope_of_a_java_file_has_the_class_its_type_names_find() {
    let Pairs { db, files } = pairs(false);
    for &(first, second, file) in &files {
        let map = file_import_map(db.db(), file);
        for (name, found) in JAVA_NAMES.iter().zip(in_body(&db, file, JAVA_NAMES)) {
            // A single import of a class the file can't use names it, for the
            // use to report, and the scope lists what the file can use.
            if map.explicit.contains_key(*name) {
                continue;
            }
            let scope = java_file_scope(db.db(), &map, name, Namespace::Type);
            assert_eq!(
                scope.len() == 1,
                found.is_some(),
                "{name} after {} {}: {found:?} in {scope:?}",
                JAVA_IMPORTS[first],
                JAVA_IMPORTS[second]
            );
        }
    }
}

#[test]
fn a_list_no_file_holds_binds_what_the_same_written_list_does() {
    for kotlin in [false, true] {
        let Pairs { db, files } = pairs(kotlin);
        for &(_, _, file) in &files {
            let imports = &vlie_item_tree::queries::item_tree(db.db(), file).imports;
            let written = file_import_map(db.db(), file);
            let asked = import_map_with(db.db(), file, imports);
            assert_eq!(
                singles(db.db(), &asked),
                singles(db.db(), &written),
                "{imports:?}"
            );
            assert_eq!(
                stars(db.db(), &asked.on_demand),
                stars(db.db(), &written.on_demand),
                "{imports:?}"
            );
            assert_eq!(asked.resolved_java_singles, written.resolved_java_singles);
            assert!(asked.diagnostics.is_empty(), "{imports:?}");
        }
    }
}

/// Each import's codes and arguments, without a place, sorted.
fn told(db: &TestDb, file: SourceFile) -> Vec<String> {
    let mut told: Vec<String> = file_import_map(db.db(), file)
        .diagnostics
        .iter()
        .map(|found| format!("{} {}", found.code(), found.args.join(" ")))
        .collect();
    told.sort();
    told
}

/// Only a clash of two imports needs both to be there: J03003 in Java, K03005
/// in Kotlin.
#[test]
fn an_import_reports_beside_another_what_it_reports_alone() {
    for (kotlin, imports, clash) in [
        (false, JAVA_IMPORTS, "J03003"),
        (true, KOTLIN_IMPORTS, "K03005"),
    ] {
        let Pairs { mut db, files } = pairs(kotlin);
        let alone: Vec<Vec<String>> = imports
            .iter()
            .enumerate()
            .map(|(at, import)| {
                let (file, _) = if kotlin {
                    db.add_kotlin(&format!("package alone{at}\n{import}"))
                } else {
                    db.add_java(&format!("package alone{at}; {import}"))
                };
                db.seal_workspace();
                told(&db, file)
            })
            .collect();
        for &(first, second, file) in &files {
            let mut expected = [alone[first].as_slice(), alone[second].as_slice()].concat();
            expected.sort();
            let mut found = told(&db, file);
            found.retain(|line| !line.starts_with(clash));
            assert_eq!(found, expected, "{} {}", imports[first], imports[second]);
        }
        assert!(
            alone.iter().any(|told| !told.is_empty()),
            "some import is at fault"
        );
        assert!(alone.iter().any(Vec::is_empty), "some import is right");
    }
}

/// One file takes each pair of imports in turn, so each answer starts from
/// what the last one left in the database.
#[test]
fn an_edited_file_answers_as_a_new_one_with_its_text_does() {
    for (kotlin, imports, names) in [
        (false, JAVA_IMPORTS, JAVA_NAMES),
        (true, KOTLIN_IMPORTS, KOTLIN_NAMES),
    ] {
        let Pairs { mut db, files } = pairs(kotlin);
        let (edited, _) = if kotlin {
            db.add_kotlin("package edited")
        } else {
            db.add_java("package edited;")
        };
        db.seal_workspace();
        for &(first, second, fresh) in &files {
            let text = fresh
                .content(db.db())
                .replace(&format!("package w{first}x{second}"), "package edited");
            db.set_file_text(edited, &text);
            let answer = |file: SourceFile| {
                let map = file_import_map(db.db(), file);
                (
                    singles(db.db(), &map),
                    stars(db.db(), &map.on_demand),
                    told(&db, file),
                    in_body(&db, file, names),
                )
            };
            assert_eq!(
                answer(edited),
                answer(fresh),
                "{} {}",
                imports[first],
                imports[second]
            );
        }
    }
}

/// A variable or method and a type of one name are found apart (JLS 6.4.2), so
/// asking for both is asking for each. The values come first (JLS 6.5.2).
#[test]
fn a_java_lookup_of_both_kinds_gives_the_values_and_then_the_types() {
    let Pairs { db, files } = pairs(false);
    let mut with_both = 0;
    for &(first, second, file) in &files {
        let map = file_import_map(db.db(), file);
        let from = file.file_id(db.db());
        for name in ["Open", "Pub", "T", "field", "D", "C", "over", "Both"] {
            let asks = |ns| ImportLookup {
                ns,
                enforce_visibility: true,
                default_imports: true,
                use_site: KotlinApiUseSite::Read,
            };
            let lookup = |ns| {
                resolve_name_via_import_map(db.db(), &map, from, name, asks(ns), &|found| found)
                    .into_vec()
            };
            let scope = |ns| java_file_scope(db.db(), &map, name, ns).into_vec();
            let asked = [Namespace::Value, Namespace::Type, Namespace::Both];
            for (reader, [values, types, both]) in
                [("lookup", asked.map(lookup)), ("scope", asked.map(scope))]
            {
                with_both += usize::from(!values.is_empty() && !types.is_empty());
                assert_eq!(
                    both,
                    [values, types].concat(),
                    "{reader} of {name} after {} {}",
                    JAVA_IMPORTS[first],
                    JAVA_IMPORTS[second]
                );
            }
        }
    }
    assert!(with_both > 0, "some pair gives a name of both kinds");
}
