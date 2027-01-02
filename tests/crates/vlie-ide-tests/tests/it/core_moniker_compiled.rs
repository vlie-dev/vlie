// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The moniker of a Kotlin function in its source and in its class file.

use std::path::Path;

use vlie_hir_queries::MemberId;
use vlie_salsa::{Language, TestDb};

use rowan::TextSize;
use vlie_hir_queries::DefKind;
use vlie_ide_symbol_queries::moniker::{identity, moniker};
use vlie_ide_symbol_queries::navigation::type_decl;

const FIXTURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../tests/crates/vlie-binary-library-tests/tests/fixtures"
);

/// A database with the types of these functions that no archive of the
/// fixtures holds.
fn database() -> TestDb {
    let mut db = TestDb::new();
    let string = "package java.lang; public class String {}";
    db.add_file_at("String.java", string, Language::Java);
    let continuation = "package kotlin.coroutines\ninterface Continuation<in T>";
    db.add_file_at("Continuation.kt", continuation, Language::Kotlin);
    db
}

/// The monikers of the functions named `name` that the class `class` of the
/// archive `jar` holds, sorted.
fn compiled(jar: &str, (package, class): (&str, &str), name: &str) -> Vec<String> {
    let mut db = database();
    db.seal_workspace();
    vlie_ide_tests::test_fixtures::use_archives(
        &mut db,
        ["stdlib-slice.jar", jar].map(|jar| Path::new(FIXTURES).join(jar)),
    );
    let db = db.db();
    let owner =
        vlie_ide_symbol_queries::archive::type_in_archive(db, 1, package, &[class.into()]).unwrap();
    let view = vlie_declaration_index::ClassViewKey::POOL;
    let mut found: Vec<_> = type_decl(db, view, owner)
        .members_by_name(db, &vlie_item_tree::Name::new(name))
        .iter()
        .map(|member| DefKind::Function(MemberId::new(owner, member.member_index)))
        .map(|function| identity(db, view, &function).unwrap().0)
        .collect();
    found.sort();
    found
}

/// The monikers of the functions that the Kotlin file `text` at `path`
/// declares as `name`, sorted.
fn declared(path: &str, text: &str, name: &str) -> Vec<String> {
    let mut db = database();
    let file = db.add_file_at(path, text, Language::Kotlin).0;
    db.seal_workspace();
    vlie_ide_tests::test_fixtures::use_archives(
        &mut db,
        [Path::new(FIXTURES).join("stdlib-slice.jar")],
    );
    let name = format!("{name}(");
    let mut found: Vec<_> = text
        .match_indices(&name)
        .map(|(at, _)| TextSize::try_from(at).unwrap())
        .map(|at| moniker(db.db(), file, at).unwrap().identifier)
        .collect();
    found.sort();
    found
}

/// REQ-9852: a member function has the moniker of its class file, also one
/// that takes a continuation, or context parameters before its receiver.
#[test]
fn a_member_function_has_the_moniker_of_its_class_file() {
    let source = include_str!(
        "../../../../../tests/crates/vlie-binary-library-tests/tests/fixtures/kotlin-overrides/Overrides.kt"
    );
    for (name, own) in [
        (
            "load",
            "lib/overrides/Base#load(ILkotlin/coroutines/Continuation;)",
        ),
        ("mix", "lib/overrides/Base#mix(Ljava/lang/String;IJ)"),
    ] {
        let found = declared("Overrides.kt", source, name);
        assert!(found.iter().any(|moniker| moniker == own), "{found:?}");
        let class = ("lib.overrides", "Base");
        assert_eq!(found, compiled("kotlin-overrides.jar", class, name));
    }
    let source = include_str!(
        "../../../../../tests/crates/vlie-binary-library-tests/tests/fixtures/kotlin-member-signatures/Signatures.kt"
    );
    let bounded = declared("Signatures.kt", source, "both");
    assert_eq!(bounded, ["lib/Base#both(Llib/Left;)"]);
    assert_eq!(
        bounded,
        compiled("kotlin-member-signatures.jar", ("lib", "Base"), "both")
    );
}

/// REQ-9852: so has a top-level one, which the class of its file holds.
#[test]
fn a_top_level_function_has_the_moniker_of_its_class_file() {
    let source = "package kotlinx.coroutines\n\
                  val first = 1\n\
                  suspend fun delay(timeMillis: Long) {}\n\
                  suspend fun delay(duration: kotlin.time.Duration) {}\n";
    let found = declared("Delay.kt", source, "delay");
    let own = "kotlinx/coroutines/DelayKt#delay(JLkotlin/coroutines/Continuation;)";
    assert!(found.iter().any(|moniker| moniker == own), "{found:?}");
    let class = ("kotlinx.coroutines", "DelayKt");
    let compiled = compiled("coroutines-slice.jar", class, "delay");
    assert!(
        compiled.iter().any(|moniker| moniker == own),
        "{compiled:?}"
    );

    let source = "package b\n\
                  context(s: String) suspend fun Int.all(n: Long) {}\n\
                  class B { context(s: String) suspend fun Int.all(n: Long) {} }";
    let parameters = "(Ljava/lang/String;IJLkotlin/coroutines/Continuation;)";
    assert_eq!(
        declared("b.kt", source, "all"),
        [
            format!("b/B#all{parameters}"),
            format!("b/BKt#all{parameters}")
        ]
    );
}
