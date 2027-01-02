// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The parts of a declaration's header as declarations of their own.

use serde_json::json;
use vlie_core::Language;
use vlie_salsa::ClasspathInput;
use vlie_script::ScriptError;
use vlie_test_mocks::TestDb;

use crate::support::{ROOT, eval, json, workspace};

const MARK: &str = "package p;\n@interface Mark {}\n";
const BOX: &str = "package p;

import q.Other;

class Box<T extends Other> {
    @Mark <R> R put(@Mark int size, R item) { return size > 0 ? item : null; }
}
abstract class Open { abstract <V> void one(V only); }
record Pair(@Mark int left, String right) {}
";
const OTHER: &str = "package q;\npublic class Other {}\n";
const TOP: &str = "package k

import q.Other as Alias

class Held(@param:p.Mark @get:Deprecated val kept: Int, passed: Alias) { val copy = passed }
fun <E> each(`in`: E): E = `in`
";

fn parts() -> TestDb {
    workspace(&[
        ("p/Mark.java", MARK),
        ("p/Box.java", BOX),
        ("q/Other.java", OTHER),
        ("k/top.kt", TOP),
    ])
}

/// What a script reads of each part `list` gives.
fn described(db: &TestDb, list: &str) -> serde_json::Value {
    json(
        db,
        &format!(
            "[[p.kind, p.name, p.target, p.location.line, p.location.column, p.owner.name] for p in {list}]"
        ),
    )
}

/// REQ-0781: every declaration of the data model has an identity and a
/// place.
#[test]
fn a_part_of_a_header_has_a_kind_a_target_and_a_place() {
    let db = parts();
    let put = "workspace.find('p.Box#put').items[0]";
    assert_eq!(
        described(&db, &format!("{put}.params + {put}.type_params")),
        json!([
            ["parameter", "size", "p/Box.java:6:31", 6, 31, "put"],
            ["parameter", "item", "p/Box.java:6:39", 6, 39, "put"],
            ["type_parameter", "R", "p/Box.java:6:12", 6, 12, "put"]
        ])
    );
    let class = "workspace.find('p.Box').items[0]";
    assert_eq!(
        described(
            &db,
            &format!(
                "{class}.type_params + {class}.imports + {put}.annotations + {put}.params[0].annotations"
            )
        ),
        json!([
            ["type_parameter", "T", "p/Box.java:5:11", 5, 11, "Box"],
            ["import", "q.Other", "q.Other", 3, 10, "Box"],
            ["annotation_use", "Mark", "p.Mark", 6, 6, "put"],
            ["annotation_use", "Mark", "p.Mark", 6, 22, "size"]
        ])
    );
    assert_eq!(
        described(
            &db,
            "workspace.find('p.Pair').items[0].record_components + workspace.find('p.Open#one').items[0].params"
        ),
        json!([
            ["record_component", "left", "p/Box.java:9:23", 9, 23, "Pair"],
            [
                "record_component",
                "right",
                "p/Box.java:9:36",
                9,
                36,
                "Pair"
            ],
            ["parameter", "only", "p/Box.java:8:47", 8, 47, "one"]
        ])
    );
}

/// An annotation with a use-site target is on the parameter or on the
/// property of a Kotlin class parameter, and an escaped name keeps its place.
#[test]
fn a_kotlin_header_places_each_declaration_it_makes() {
    let db = parts();
    let held = "workspace.find('k.Held').items[0]";
    let constructor = format!("{held}.constructors[0]");
    assert_eq!(
        described(&db, &format!("{constructor}.params + {held}.imports")),
        json!([
            ["parameter", "kept", "k/top.kt:5:46", 5, 46, "Held"],
            ["parameter", "passed", "k/top.kt:5:57", 5, 57, "Held"],
            ["import", "q.Other", "q.Other", 3, 10, "Held"]
        ])
    );
    assert_eq!(
        json(
            &db,
            &format!(
                "[[a.name, a.location.column] for a in {constructor}.params[0].annotations + {held}.properties[0].annotations]"
            )
        ),
        json!([["p.Mark", 21], ["Deprecated", 31]])
    );
    assert_eq!(
        described(&db, "workspace.find('k.each').items[0].params"),
        json!([["parameter", "in", "k/top.kt:6:14", 6, 14, "each"]])
    );
}

/// A part's target and the name at its place both lead back to it, one
/// without a body and a method's type parameter too.
#[test]
fn a_parts_target_selects_it_again() {
    let db = parts();
    for list in [
        "workspace.find('p.Box#put').items[0].params",
        "workspace.find('p.Box#put').items[0].type_params",
        "workspace.find('p.Box').items[0].type_params",
        "workspace.find('p.Open#one').items[0].params",
        "workspace.find('p.Open#one').items[0].type_params",
        "workspace.find('k.each').items[0].params",
    ] {
        assert_eq!(
            json(
                &db,
                &format!(
                    "parts = {list}\nlen(parts) > 0 and [workspace.find(p.target).items == [p] for p in parts] == [True] * len(parts)"
                )
            ),
            json!(true),
            "{list}"
        );
    }
    // The parameter `item` in the body is the one the header declares.
    assert_eq!(
        json(
            &db,
            "f = workspace.file('p/Box.java')
found = f.resolve((6, 65))
[d.kind for d in found] + [found[0] == workspace.find('p.Box#put').items[0].params[1]]"
        ),
        json!(["parameter", true])
    );
}

/// A part has the calls of a declaration, about itself or about the type an
/// annotation or an import names.
#[test]
fn a_part_answers_the_calls_of_a_declaration() {
    let db = parts();
    assert_eq!(
        json(
            &db,
            "put = workspace.find('p.Box#put').items[0]
size, item = put.params
[size.refs().total, item.refs().total, size.type.name, item.type.name, size.callers().total,
 'size' in size.hover()]"
        ),
        json!([1, 1, "int", "R", 0, true])
    );
    assert_eq!(
        json(
            &db,
            "box = workspace.find('p.Box').items[0]
mark = box.methods[0].annotations[0]
other = box.imports[0]
bare = workspace.find('p.Open#one').items[0].params[0]
[mark.type.name, mark.refs() == workspace.find('p.Mark').items[0].refs(), other.type.name,
 other.subtypes().total, mark.language, bare.type.name, bare.refs().total]"
        ),
        json!(["p.Mark", true, "q.Other", 0, "java", "V", 0])
    );
    assert!(matches!(
        eval(&db, "workspace.find('p.Box#put').items[0].params[0].subtypes()"),
        Err(ScriptError::Raised(text)) if text.contains("`subtypes` needs a type")
    ));
}

/// A class file writes no header, so its parts have no place, and an
/// annotation still leads to its type.
#[test]
fn a_librarys_parts_have_no_place() {
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        assert!(std::env::var_os("CI").is_none());
        return;
    };
    let mut db = TestDb::new();
    let classpath = ClasspathInput::new(db.db(), vec![jdk.clone()].into());
    db.db_mut().set_classpath(classpath);
    db.add_file_at(&format!("{ROOT}/A.java"), "class A {}", Language::Java);
    db.seal_workspace();
    assert_eq!(
        json(
            &db,
            "space = workspace.find('java.lang.Character#isSpace').items[0]
get = workspace.find('java.util.List#get').items[0]
mark, index = space.annotations[0], get.params[0]
[mark.target, mark.location, mark.type.name, index.kind, index.target, index.location, index.type.name,
 index.owner == get]"
        ),
        json!([
            "java.lang.Deprecated", null, "java.lang.Deprecated", "parameter", null, null, "int", true
        ])
    );
}
