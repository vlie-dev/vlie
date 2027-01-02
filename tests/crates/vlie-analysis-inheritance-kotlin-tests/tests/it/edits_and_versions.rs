// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What an edit of the file that declares a supertype changes, what it
//! leaves alone, and that no language version changes a verdict.

use std::sync::Arc;

use construction::KotlinCyclicConstructorDelegationCheck as ConstructorCycleCheck;
use expansive_inheritance::KotlinExpansiveInheritanceCheck as ExpansiveCheck;
use inheritance::{
    KotlinCyclicInheritanceCheck as CycleCheck,
    KotlinDataClassInheritedMemberCheck as DataClassCheck,
    KotlinFunInterfaceInheritedMembersCheck as FunInterfaceCheck,
    KotlinOverrideDefaultValueCheck as OverrideDefaultCheck,
    KotlinOverrideRulesCheck as OverrideCheck,
    KotlinSealedSupertypeInLocalClassCheck as LocalCheck, KotlinSupertypeListCheck as ListCheck,
    KotlinValueClassRecursiveContainmentCheck as ValueCheck,
};
use parking_lot::Mutex;
use vlie_analysis_hir_context::HirFileCheck;
use vlie_analysis_inheritance_kotlin::hir::construction::KotlinInstanceAccessBeforeSuperCallCheck as AccessCheck;
use vlie_analysis_inheritance_kotlin::hir::super_calls::KotlinSuperDefaultCallCheck as SuperCheck;
use vlie_analysis_inheritance_kotlin::semantic::{
    construction, expansive_inheritance, inheritance,
};
use vlie_analysis_semantic_context::semantic::SemanticCheck;
use vlie_core::KotlinVersion;
use vlie_diagnostics::DiagnosticKind as Kind;
use vlie_salsa::{FileId, SourceFile, TestDb};

use crate::case::{Report, kotlin, reported, reported_hir};

/// `check` reports `expected` in `source` after each text of the other file.
#[track_caller]
fn follows<C: SemanticCheck + 'static>(check: fn() -> C, source: &str, edits: &[(&str, &[Kind])]) {
    follows_reports(source, edits, |db, file| reported(db, file, check()));
}

#[track_caller]
fn follows_hir<C: HirFileCheck>(check: fn() -> C, source: &str, edits: &[(&str, &[Kind])]) {
    follows_reports(source, edits, |db, file| reported_hir(db, file, &check()));
}

#[track_caller]
fn follows_reports(
    source: &str,
    edits: &[(&str, &[Kind])],
    reports: impl Fn(&TestDb, SourceFile) -> Vec<Report>,
) {
    let (mut db, file) = kotlin(source).and_kotlin("").open();
    let other = db.db().lookup_file(FileId::new(1)).expect("the other file");
    for (text, expected) in edits {
        db.set_file_text(other, text);
        let kinds: Vec<_> = reports(&db, file)
            .into_iter()
            .map(|report| report.0)
            .collect();
        assert_eq!(kinds, *expected, "after: {text}");
    }
}

#[test]
fn the_rules_of_a_supertype_list_follow_the_declared_class() {
    follows(
        || ListCheck,
        "class A : S()",
        &[
            ("", &[]),
            ("open class S", &[]),
            ("class S", &[Kind::KFinalSupertype]),
            ("object S", &[Kind::KSingletonInSupertype]),
            ("package p\nclass S", &[]),
            ("enum class S", &[Kind::KFinalSupertype]),
            ("class R\ntypealias S = R", &[Kind::KFinalSupertype]),
            ("abstract class S", &[]),
        ],
    );
    follows(
        || ListCheck,
        "class A : S, O()\nopen class O",
        &[
            ("interface S", &[]),
            ("open class S", &[Kind::KManyClassesInSupertypeList]),
            ("typealias S = Any", &[]),
            ("interface S", &[]),
        ],
    );
}

#[test]
fn a_delegated_supertype_follows_the_declared_kind() {
    follows(
        || ListCheck,
        "class A(s: S) : S by s",
        &[
            ("interface S", &[]),
            ("open class S", &[Kind::KDelegationNotToInterface]),
            ("fun interface S { fun f() }", &[]),
        ],
    );
}

#[test]
fn a_local_class_follows_the_sealed_modifier() {
    follows(
        || LocalCheck,
        "fun f() { class L : S() }",
        &[
            ("open class S", &[]),
            ("sealed class S", &[Kind::KSealedSupertypeInLocalClass]),
            ("abstract class S", &[]),
        ],
    );
}

#[test]
fn a_generated_member_follows_the_inherited_one() {
    let conflict = Kind::KDataClassInheritedMemberConflict;
    let defaults = Kind::KDataClassCopyOverrideDefaultValues;
    follows(
        || DataClassCheck,
        "data class A(val x: Int) : S()",
        &[
            ("open class S", &[]),
            ("open class S { fun component1(): Int = 1 }", &[conflict]),
            ("open class S { open fun component1(): Int = 1 }", &[]),
            (
                "open class S { open fun component1(): String = \"\" }",
                &[conflict],
            ),
            ("open class S { fun component2(): Int = 1 }", &[]),
            (
                "open class S { open fun copy(x: Int): S = this }",
                &[defaults],
            ),
            (
                "open class S { fun copy(x: Int): S = this }",
                &[conflict, defaults],
            ),
            ("open class S { fun copy(x: String): S = this }", &[]),
        ],
    );
}

#[test]
fn the_count_of_abstract_methods_follows_the_supertype() {
    let invalid = Kind::KFunInterfaceInvalidMembers;
    follows(
        || FunInterfaceCheck,
        "fun interface A : S",
        &[
            ("interface S", &[invalid]),
            ("interface S { fun f() }", &[]),
            ("interface S { fun f(); fun g() }", &[invalid]),
            ("interface S { fun f(); fun g() {} }", &[]),
            ("interface R { fun f() }\ninterface S : R", &[]),
        ],
    );
}

#[test]
fn an_override_follows_the_overridden_member() {
    follows(
        || OverrideCheck,
        "class A : S() { override fun f(): Number = 1 }",
        &[
            ("open class S", &[Kind::KNothingToOverride]),
            ("open class S { open fun f(): Number = 1 }", &[]),
            (
                "open class S { fun f(): Number = 1 }",
                &[Kind::KOverridingFinalMember],
            ),
            (
                "open class S { open fun f(): Int = 1 }",
                &[Kind::KOverrideReturnTypeMismatch],
            ),
            (
                "open class S { open suspend fun f(): Number = 1 }",
                &[Kind::KSuspendOverrideMismatch],
            ),
            ("open class S { open fun f(): Any = 1 }", &[]),
        ],
    );
}

#[test]
fn a_conflict_follows_the_type_parameter_of_the_supertype() {
    let source = "class A : S<Int>, R\ninterface R { fun f() }";
    follows(
        || OverrideCheck,
        source,
        &[
            ("interface S<T> { fun f() {} }", &[]),
            (
                "interface S<T> : U\ninterface U { fun f() {} }",
                &[Kind::KInheritedMemberConflict],
            ),
            (
                "interface S<T> { fun f() }",
                &[Kind::KAbstractMemberNotImplemented],
            ),
        ],
    );
}

#[test]
fn a_restated_default_follows_the_overridden_function() {
    follows(
        || OverrideDefaultCheck,
        "class A : S() { override fun f(a: Int = 1) {} }",
        &[
            ("open class S", &[]),
            (
                "open class S { open fun f(a: Int) {} }",
                &[Kind::KDefaultValueInOverride],
            ),
            ("open class S { open fun f(a: String) {} }", &[]),
        ],
    );
}

#[test]
fn a_name_in_an_object_literal_follows_its_supertype() {
    let access = Kind::KInstanceAccessBeforeSuperCall;
    follows_hir(
        || AccessCheck,
        "open class B(a: Any)\nclass A : B(object : S { val y = x }) { val x = 1 }",
        &[
            ("", &[]),
            ("interface S", &[access]),
            ("interface S { val x: Int get() = 1 }", &[]),
            ("interface S { fun z() }", &[access]),
            ("interface R { val x: Int get() = 1 }\ninterface S : R", &[]),
        ],
    );
}

#[test]
fn a_contained_value_class_follows_its_parameter() {
    let recursive = Kind::KValueClassRecursiveContainment;
    follows(
        || ValueCheck,
        "@JvmInline value class A(val b: B)",
        &[
            ("@JvmInline value class B(val i: Int)", &[]),
            ("@JvmInline value class B(val a: A)", &[recursive]),
            ("class B(val a: A)", &[]),
            ("@JvmInline value class B(val b: B)", &[recursive]),
        ],
    );
}

/// How many override tables `check` builds for `source` after each text of
/// the other file.
#[track_caller]
fn builds<C: SemanticCheck + 'static>(check: fn() -> C, source: &str, edits: &[(&str, usize)]) {
    builds_with(source, edits, |db, file| {
        reported(db, file, check());
    });
}

#[track_caller]
fn builds_hir<C: HirFileCheck>(check: fn() -> C, source: &str, edits: &[(&str, usize)]) {
    builds_with(source, edits, |db, file| {
        reported_hir(db, file, &check());
    });
}

#[track_caller]
fn builds_with(source: &str, edits: &[(&str, usize)], reports: impl Fn(&TestDb, SourceFile)) {
    let logs = Arc::new(Mutex::new(None));
    let mut db = TestDb::with_logs(Arc::clone(&logs));
    let (file, _) = db.add_kotlin(source);
    let (other, _) = db.add_kotlin("");
    db.seal_workspace();
    for (text, expected) in edits {
        db.set_file_text(other, text);
        *logs.lock() = Some(Vec::new());
        reports(&db, file);
        let executed = logs.lock().take().unwrap_or_default();
        let built = executed
            .iter()
            .filter(|query| query.contains("build_table"))
            .count();
        assert_eq!(built, *expected, "after: {text}");
    }
}

#[test]
fn an_edit_of_a_body_or_a_comment_leaves_the_override_table() {
    let edits = [
        ("open class S { open fun f(a: Int): Int { return 1 } }", 1),
        ("open class S { open fun f(a: Int): Int { return 2 } }", 0),
        (
            "open class S { /** Doc. */ open fun f(a: Int): Int { return 2 } }",
            0,
        ),
        ("open class S { open fun f(a: Int): Long { return 2 } }", 1),
    ];
    builds(|| DataClassCheck, "data class A(val x: Int) : S()", &edits);
    builds(
        || OverrideCheck,
        "class A : S() { override fun f(a: Int): Int = 1 }",
        &edits,
    );
    builds(
        || OverrideDefaultCheck,
        "class A : S() { override fun f(a: Int = 1): Int = 1 }",
        &edits,
    );
    let edits = [
        ("interface S { fun f() { val x = 1 }; fun g() }", 1),
        ("interface S { fun f() { val x = 2 }; fun g() }", 0),
        ("interface S { fun f(); fun g() }", 1),
    ];
    builds(|| FunInterfaceCheck, "fun interface A : S", &edits);
}

#[test]
fn a_declaration_that_inherits_nothing_builds_no_table() {
    let nothing = [("open class S { open fun f() {} }", 0)];
    builds(|| DataClassCheck, "data class A(val x: Int)", &nothing);
    builds(|| DataClassCheck, "class A : S()", &nothing);
    builds(
        || FunInterfaceCheck,
        "interface A : I\ninterface I",
        &nothing,
    );
    builds(|| OverrideCheck, "class A { fun f() {} }", &nothing);
    builds(
        || OverrideDefaultCheck,
        "class A : S() { fun f(a: Int = 1) {} }",
        &nothing,
    );
    builds_hir(|| SuperCheck, "class A : S() { fun g() { f() } }", &nothing);
}

#[test]
fn no_language_version_changes_a_verdict() {
    let latest = KotlinVersion::LATEST;
    for version in [
        KotlinVersion::MIN,
        KotlinVersion::new(2, 1),
        KotlinVersion::new(2, 2),
        latest,
    ] {
        let case = |source: &str| kotlin(source).in_language(version);
        case("class «A» : B()\nopen class «B» : A()")
            .reports_marked(CycleCheck, Kind::KCyclicInheritance);
        case("class A : «B»()\nclass B").reports_marked(ListCheck, Kind::KFinalSupertype);
        case("interface I\nclass A : I, «I»")
            .reports_marked(ListCheck, Kind::KSupertypeAppearsTwice);
        case("fun f() { class L : «S»() }\nsealed class S").reports(
            LocalCheck,
            [(Kind::KSealedSupertypeInLocalClass, &["S", "L"][..])],
        );
        case("open class S { fun component1(): Int = 1 }\ndata class «A»(val x: Int) : S()")
            .reports(
                DataClassCheck,
                [(
                    Kind::KDataClassInheritedMemberConflict,
                    &["component1", "S"][..],
                )],
            );
        case("interface S\nfun interface «A» : S").reports(
            FunInterfaceCheck,
            [(Kind::KFunInterfaceInvalidMembers, &[][..])],
        );
        case("class A { override fun «f»() {} }")
            .reports_marked(OverrideCheck, Kind::KNothingToOverride);
        let source = "open class S { open fun f(a: Int = 1) {} }
            class A : S() { fun g() { super.«f»() } }";
        case(source).reports_hir_marked(&SuperCheck, Kind::KSuperCallWithDefaultParameters);
        case("open class B(a: Int)\nclass A : B(«x») { val x = 1 }")
            .reports_hir_marked(&AccessCheck, Kind::KInstanceAccessBeforeSuperCall);
        case("@JvmInline value class «A»(val a: A)")
            .reports_marked(ValueCheck, Kind::KValueClassRecursiveContainment);
        case("class A { constructor() : «this()» }").reports(
            ConstructorCycleCheck,
            [(Kind::KCyclicConstructorDelegation, &[][..])],
        );
        case("interface G<T>\nclass «A»<T> : G<A<A<T>>>")
            .reports(ExpansiveCheck, [(Kind::KExpansiveInheritance, &["T"][..])]);
    }
}
