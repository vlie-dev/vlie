// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The use-site variance of a type argument against the variance of the type
//! parameter it fills. kotlinc 2.5.0 gives the verdict of each source, and
//! kotlinc 2.0.10 those under "before 2.0.20".

use std::collections::{BTreeMap, BTreeSet};

use vlie_analysis_declarations_kotlin::semantic::generics::KotlinProjectionConflictCheck;
use vlie_core::{KotlinCompilerVersion, KotlinVersion, TargetVersions};
use vlie_diagnostics::DiagnosticKind::{
    KProjectionConflict as Conflict, KRedundantProjection as Redundant,
};
use vlie_salsa::{DiagnosticsConfig, LanguageVersions, TestDb};

use crate::marked::{Expected, Fixture, reports_of};

const CLASSES: &str = "class Source<out T>
class Sink<in T>
class Box<T>
class Two<out A, in B>
typealias Swap<A, B> = Two<B, A>
class Outer<out T> { inner class In<in S> }\n";

fn projections() -> Fixture {
    Fixture::new(|| Box::new(KotlinProjectionConflictCheck)).with("Classes.kt", CLASSES)
}

#[track_caller]
fn all_report(cases: &[(&str, &[Expected<'_>])]) {
    for (source, expected) in cases {
        projections().reports(source, expected);
    }
}

#[test]
fn a_projection_against_the_declared_variance_names_both_and_the_parameter() {
    all_report(&[
        (
            "fun f(x: Source<«in Int»>) {}",
            &[(Conflict, &["in", "out", "T"])],
        ),
        (
            "fun f(x: Sink<«out Int»>) {}",
            &[(Conflict, &["out", "in", "T"])],
        ),
        (
            "fun f(x: Two<Int, «out Int»>) {}",
            &[(Conflict, &["out", "in", "B"])],
        ),
        (
            "fun f(x: Source<«in Int»>?) {}",
            &[(Conflict, &["in", "out", "T"])],
        ),
        (
            "fun f(x: (Source<«in Int»>) -> Unit) {}",
            &[(Conflict, &["in", "out", "T"])],
        ),
        (
            "fun f(x: Any) { x as Source<«in Int»> }",
            &[(Conflict, &["in", "out", "T"])],
        ),
        (
            "fun f(x: Source<«in (() -> Unit)»>) {}",
            &[(Conflict, &["in", "out", "T"])],
        ),
    ]);
}

#[test]
fn every_written_type_of_a_declaration_is_checked() {
    for source in [
        "fun f(x: Source<«in Int»>.() -> Unit) {}",
        "class C<T : Source<«in Int»>>",
        "class C : Comparable<Source<«in Int»>>",
        "typealias A = Source<«in Int»>",
        "fun Source<«in Int»>.f() {}",
        "val Source<«in Int»>.p get() = 1",
        "fun f(x: Source<«in (Int)»>) {}",
        "fun f(x: Source<«in Int?»>) {}",
        "fun f(x: Box<Source<«in Int»>>) {}",
        // An argument that doesn't resolve is projected all the same.
        "fun f(x: Source<«in Missing»>) {}",
    ] {
        projections().reports(source, &[(Conflict, &["in", "out", "T"])]);
    }
}

#[test]
fn a_projection_inside_another_is_checked_by_itself() {
    projections().reports(
        "fun f(x: Sink<«out Source<«in Int»>»>) {}",
        &[
            (Conflict, &["out", "in", "T"]),
            (Conflict, &["in", "out", "T"]),
        ],
    );
}

#[test]
fn a_projection_that_repeats_the_declared_variance_is_redundant() {
    all_report(&[
        (
            "fun f(x: Source<«out Int»>) {}",
            &[(Redundant, &["out", "T"])],
        ),
        ("fun f(x: Sink<«in Int»>) {}", &[(Redundant, &["in", "T"])]),
        (
            "fun f(x: Box<Source<«out Int»>>) {}",
            &[(Redundant, &["out", "T"])],
        ),
        (
            "fun f(x: Source<«out @Suppress(\"\") Int»>) {}",
            &[(Redundant, &["out", "T"])],
        ),
    ]);
}

#[test]
fn each_argument_is_held_against_its_own_parameter() {
    all_report(&[
        (
            "fun f(x: Two<«in Int», «in Int»>) {}",
            &[(Conflict, &["in", "out", "A"]), (Redundant, &["in", "B"])],
        ),
        (
            "fun f(x: Outer<«in Int»>.In<«out Int»>) {}",
            &[
                (Conflict, &["in", "out", "T"]),
                (Conflict, &["out", "in", "S"]),
            ],
        ),
    ]);
}

#[test]
fn an_argument_with_no_projection_or_an_invariant_parameter_has_nothing_to_conflict() {
    for source in [
        "fun f(x: Source<Int>, y: Sink<Int>) {}",
        "fun f(x: Box<out Int>, y: Box<in Int>) {}",
        "fun f(x: Source<*>, y: Sink<*>) {}",
        "class out\nfun f(x: Sink<out>) {}",
        "fun f(x: Source<@Suppress(\"\") () -> Unit>) {}",
        // The type written by hand fills its parameter the other way round.
        "fun f(x: Swap<in Int, out Int>) {}",
    ] {
        projections().silent(source);
    }
}

/// `in *` is a modifier error of its own, and no variance.
#[test]
fn a_star_has_no_variance_even_with_a_modifier() {
    projections()
        .malformed()
        .silent("fun f(x: Source<in *>, y: Source<out *>) {}");
}

#[test]
fn arguments_that_match_no_parameter_are_not_judged() {
    for source in [
        "fun f(x: Source<in Int, Int>) {}",
        "fun f(x: Two<in Int>) {}",
        "fun f(x: Missing<in Int>) {}",
        "fun <T> f(x: T<in Int>) {}",
    ] {
        projections().silent(source);
    }
    projections().malformed().silent("fun f(x: Source<>) {}");
}

/// The marked reports of `source` where `configure` has set up the database.
#[track_caller]
fn configured(source: &str, redundant: bool, configure: impl Fn(&mut TestDb)) {
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin(source);
    db.add_kotlin(CLASSES);
    db.seal_workspace();
    configure(&mut db);
    let found: Vec<_> = reports_of(&db, file, Box::new(KotlinProjectionConflictCheck))
        .into_iter()
        .map(|(start, end, kind, _)| (&source[start..end], kind))
        .collect();
    let expected = if redundant {
        vec![("out Int", Redundant)]
    } else {
        Vec::new()
    };
    assert_eq!(found, expected, "reports of: {source}");
}

#[test]
fn a_configuration_that_turns_the_redundant_warning_off_keeps_the_conflict() {
    let mut db = TestDb::new();
    let source = "fun f(x: Source<out Int>, y: Source<in Int>) {}";
    let (file, _) = db.add_kotlin(source);
    db.add_kotlin(CLASSES);
    db.seal_workspace();
    let config = DiagnosticsConfig::new(
        db.db(),
        BTreeSet::from(["K09018".to_string()]),
        BTreeSet::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        true,
        None,
        None,
    );
    db.db_mut().set_diagnostics_config(config);
    let found: Vec<_> = reports_of(&db, file, Box::new(KotlinProjectionConflictCheck))
        .into_iter()
        .map(|(start, _, kind, _)| (start, kind))
        .collect();
    assert_eq!(found, [(source.find("in Int").unwrap(), Conflict)]);
}

fn compiled_by(release: KotlinCompilerVersion) -> impl Fn(&mut TestDb) {
    move |db| {
        let versions = LanguageVersions::new(
            db.db(),
            BTreeMap::new(),
            TargetVersions {
                kotlin: KotlinVersion::V2_0,
                kotlin_compiler: Some(release),
                ..TargetVersions::default()
            },
        );
        db.db_mut().set_language_versions(versions);
    }
}

const BEFORE: KotlinCompilerVersion = KotlinCompilerVersion::new(2, 0, 10);
const SINCE: KotlinCompilerVersion = KotlinCompilerVersion::new(2, 0, 20);

/// The types declarations state for themselves, which every release checks.
#[test]
fn a_compiler_before_2_0_20_checks_the_types_of_declarations() {
    for source in [
        "fun f(x: Source<out Int>) {}",
        "fun f(): Source<out Int>? = null",
        "val x: List<Source<out Int>> = emptyList()",
        "val x: (Source<out Int>) -> Unit = {}",
        "val x: Source<out Int>.() -> Unit = {}",
        "val x = object : Comparable<Source<out Int>> {}",
        "val x = object : Comparable<Source<out Int>> {} as Any",
        "fun f() { val x = { y: Source<out Int> -> y } }",
        "fun f() { val x: Source<out Int>? = null }",
    ] {
        configured(source, true, compiled_by(BEFORE));
        configured(source, true, compiled_by(SINCE));
    }
}

#[test]
fn a_compiler_before_2_0_20_leaves_the_types_of_expressions_receivers_bounds_and_getters() {
    for source in [
        "fun f(x: Any) = x as? List<Source<out Int>>",
        "fun f(x: Any) = x is Source<out Int>",
        "fun f(x: Any) = when (x) { is List<Source<out Int>> -> 1; else -> 0 }",
        "fun f() = emptyList<Source<out Int>>()",
        "fun f(x: Any) = x as? (Source<out Int>) -> Unit",
        "fun Source<out Int>.f() {}",
        "class C<T : Source<out Int>>",
        "class C<T> where T : Source<out Int>",
        "val x get(): Source<out Int>? = null",
    ] {
        configured(source, false, compiled_by(BEFORE));
        configured(source, true, compiled_by(SINCE));
    }
}

/// The conflict is an error of every release.
#[test]
fn the_release_of_the_compiler_decides_the_redundant_projection_alone() {
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin("fun f(x: Any) = x as Source<in Int>");
    db.add_kotlin(CLASSES);
    db.seal_workspace();
    compiled_by(BEFORE)(&mut db);
    let found = reports_of(&db, file, Box::new(KotlinProjectionConflictCheck));
    let kinds: Vec<_> = found.iter().map(|report| report.2).collect();
    assert_eq!(kinds, [Conflict]);
}

#[test]
fn declaration_variance_is_read_from_binary_metadata() {
    projections()
        .archive(
            "/virtual/flow.jar",
            include_bytes!(
                "../../../vlie-binary-library-tests/tests/fixtures/kotlin-multifile-overloads.jar"
            ),
        )
        .reports(
            "import lib.flow.Flow\nfun f(x: Flow<«in String»>, y: Flow<String>, z: Flow<*>) {}",
            &[(Conflict, &["in", "out", "T"])],
        );
}
