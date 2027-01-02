// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `actual` class a source set reads for an `expect` class.

use vlie_declaration_index::actuals::has_expect_classes;
use vlie_declaration_index::{ClassViewKey, canonical_in_view};
use vlie_salsa::{FileId, TestDb};

use super::{Log, compile, depending, id, library_class, refining, shown, source_class};

/// The class the source set `reader` reads for `path` of `file`.
fn read(fixture: &TestDb, reader: &str, file: FileId, path: &[&str]) -> String {
    let db = fixture.db();
    let view = ClassViewKey::of_kotlin_compilation(db, id(reader));
    shown(
        db,
        canonical_in_view(db, view, source_class(db, file, "p", path)),
    )
}

const EXPECT: &str = "package p\nexpect class C { class N { class Deep } class Only }\nclass Plain";
const ACTUAL: &str = "package p\nactual class C { actual class N { actual class Deep } }";

/// Kotlin matches an `expect` class with the `actual` of the same name in a
/// source set that refines the one declaring it.
#[test]
fn an_actual_needs_its_modifier_its_name_and_its_source_set() {
    let mut fixture = TestDb::new();
    let (_, common) = fixture.add_kotlin(EXPECT);
    let texts = [
        ACTUAL,
        // Neither another declaration of the name nor an actual of another
        // name or package is one.
        "package p\nclass C",
        "package p\nactual class Other",
        "package q\nactual class C",
        // A source set that doesn't refine `common`.
        ACTUAL,
    ];
    let files = texts.map(|text| fixture.add_kotlin(text).1);
    fixture.seal_workspace();
    let [jvm, plain, renamed, moved, stranger] = files;
    compile(
        &mut fixture,
        &[
            (common, "common"),
            (jvm, "jvm"),
            (plain, "plain"),
            (renamed, "renamed"),
            (moved, "moved"),
            (stranger, "stranger"),
        ],
        [
            ("common", refining(&[])),
            ("jvm", refining(&["common"])),
            ("plain", refining(&["common"])),
            ("renamed", refining(&["common"])),
            ("moved", refining(&["common"])),
            ("stranger", depending(&["common"])),
        ],
    );
    assert!(has_expect_classes(fixture.db()));
    for reader in ["common", "plain", "renamed", "moved", "stranger"] {
        assert_eq!(read(&fixture, reader, common, &["C"]), "0:p.C", "{reader}");
    }
    for (path, expected) in [
        (&["C"][..], "1:p.C"),
        (&["C", "N"], "1:p.C.N"),
        (&["C", "N", "Deep"], "1:p.C.N.Deep"),
        // The actual class lacks the member, so the expected one is all
        // there is to read.
        (&["C", "Only"], "0:p.C.Only"),
        (&["Plain"], "0:p.Plain"),
        (&["Gone"], "0:p.Gone"),
    ] {
        assert_eq!(read(&fixture, "jvm", common, path), expected, "{path:?}");
    }
    assert_eq!(read(&fixture, "jvm", jvm, &["C"]), "1:p.C");
    let db = fixture.db();
    let expect = source_class(db, common, "p", &["C"]);
    assert_eq!(canonical_in_view(db, ClassViewKey::POOL, expect), expect);
    let library = library_class(db, "p", &["C"]);
    let view = ClassViewKey::of_kotlin_compilation(db, id("jvm"));
    assert_eq!(canonical_in_view(db, view, library), library);
}

/// Where two source sets on the way supply an `actual`, the nearest to the
/// reader wins.
#[test]
fn the_nearest_actual_is_read() {
    let mut fixture = TestDb::new();
    let (_, common) = fixture.add_kotlin(EXPECT);
    let (_, middle) = fixture.add_kotlin(ACTUAL);
    let (_, leaf) = fixture.add_kotlin(ACTUAL);
    let (_, empty) = fixture.add_kotlin("package p\nclass Unrelated");
    fixture.seal_workspace();
    compile(
        &mut fixture,
        &[
            (common, "common"),
            (middle, "middle"),
            (leaf, "leaf"),
            (empty, "test"),
        ],
        [
            ("common", refining(&[])),
            ("middle", refining(&["common"])),
            ("leaf", refining(&["middle"])),
            ("test", depending(&["leaf"])),
            ("sibling", refining(&["middle"])),
        ],
    );
    for (reader, expected) in [
        ("common", "0:p.C"),
        ("middle", "1:p.C"),
        ("leaf", "2:p.C"),
        ("sibling", "1:p.C"),
        ("test", "2:p.C"),
    ] {
        assert_eq!(read(&fixture, reader, common, &["C"]), expected, "{reader}");
    }
}

/// The search for `expect` classes reads the source sets another one
/// refines, and no file at all without such an edge.
#[test]
fn only_a_shared_source_set_is_searched_for_expect_classes() {
    for (jvm, searched, found) in [
        (depending(&["common"]), 0, false),
        (refining(&["common"]), 1, true),
    ] {
        let (mut fixture, log) = Log::of_new_db();
        let (_, common) = fixture.add_kotlin(EXPECT);
        let (_, platform) = fixture.add_kotlin(ACTUAL);
        fixture.seal_workspace();
        compile(
            &mut fixture,
            &[(common, "common"), (platform, "jvm")],
            [("common", refining(&[])), ("jvm", jvm)],
        );
        let trees = log.runs("item_tree", || {
            assert_eq!(has_expect_classes(fixture.db()), found);
        });
        assert_eq!(trees, searched);
    }
    // Neither does a workspace without compilations or one without files.
    let mut fixture = TestDb::new();
    fixture.add_kotlin(EXPECT);
    assert!(!has_expect_classes(fixture.db()));
    fixture.seal_workspace();
    assert!(!has_expect_classes(fixture.db()));
}

/// Writing or removing either modifier in a warm database gives what a new
/// one gives. An edit that leaves the headers alone reads no class again.
#[test]
fn an_edited_modifier_matches_the_classes_anew() {
    let (mut fixture, log) = Log::of_new_db();
    let (expect, common) = fixture.add_kotlin(EXPECT);
    let (actual, jvm) = fixture.add_kotlin(ACTUAL);
    fixture.seal_workspace();
    compile(
        &mut fixture,
        &[(common, "common"), (jvm, "jvm")],
        [("common", refining(&[])), ("jvm", refining(&["common"]))],
    );
    assert_eq!(read(&fixture, "jvm", common, &["C"]), "1:p.C");
    for (file, text, expected) in [
        (actual, "package p\nclass C", "0:p.C"),
        (actual, ACTUAL, "1:p.C"),
        (expect, "package p\nclass C", "0:p.C"),
        (expect, EXPECT, "1:p.C"),
        (actual, "package p\nactual class D", "0:p.C"),
        (actual, ACTUAL, "1:p.C"),
    ] {
        fixture.set_file_text(file, text);
        assert_eq!(read(&fixture, "jvm", common, &["C"]), expected, "{text}");
    }
    fixture.set_file_text(actual, &format!("{ACTUAL}\n// a comment"));
    let runs = log.runs("expect_class_files", || {
        assert_eq!(read(&fixture, "jvm", common, &["C"]), "1:p.C");
    });
    assert_eq!(runs, 0, "the edited file is in no shared source set");
}
