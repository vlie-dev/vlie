// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The rules for a class whose supertypes come from a library.
//!
//! The library is `tests/fixtures/kotlin-supertypes.jar`, whose source is
//! beside it. The verdicts are those of kotlinc 2.5.0 for the same
//! declarations compiled against it.

use inheritance::{
    KotlinDataClassInheritedMemberCheck as DataClassCheck,
    KotlinFunInterfaceInheritedMembersCheck as FunInterfaceCheck,
    KotlinOverrideDefaultValueCheck as OverrideDefaultCheck,
    KotlinOverrideRulesCheck as OverrideCheck,
    KotlinSealedSupertypeInLocalClassCheck as LocalCheck, KotlinSupertypeListCheck as ListCheck,
};
use vlie_analysis_inheritance_kotlin::hir::construction::KotlinInstanceAccessBeforeSuperCallCheck as AccessCheck;
use vlie_analysis_inheritance_kotlin::hir::super_calls::KotlinSuperDefaultCallCheck as SuperCheck;
use vlie_analysis_inheritance_kotlin::semantic::inheritance;
use vlie_analysis_semantic_context::semantic::SemanticCheck;
use vlie_diagnostics::DiagnosticKind as Kind;
use vlie_salsa::TestDb;

use crate::case::{Case, install_library, kotlin, reported, set_library};

/// Without `Object`, which the classes of the library extend, what they
/// inherit isn't known.
fn using(source: &str) -> Case {
    kotlin(&format!("package app\nimport lib.*\n{source}"))
        .with_library()
        .and_java("package java.lang; public class Object {}")
        .and_java("package java.lang; public final class String {}")
}

/// `source` has a mark for each of `expected`.
#[track_caller]
fn reports(check: impl SemanticCheck + 'static, source: &str, expected: &[(Kind, &[&str])]) {
    using(source).reports(check, expected.iter().copied());
}

#[test]
fn a_sealed_class_of_a_library_is_closed() {
    for (source, subclass, sealed) in [
        ("class A : ««Sealed»»()", "A", "Sealed"),
        ("class A : ««SealedFace»»", "A", "SealedFace"),
        ("object A : ««SealedFace»»", "A", "SealedFace"),
    ] {
        reports(
            ListCheck,
            source,
            &[
                (
                    Kind::KSealedInheritorInDifferentPackage,
                    &[subclass, "lib", sealed],
                ),
                (
                    Kind::KSealedInheritorInDifferentModule,
                    &[subclass, "<library>", sealed],
                ),
            ],
        );
    }
    // The package of the library is still another module.
    kotlin("package lib\nclass A : «Sealed»()")
        .with_library()
        .reports(
            ListCheck,
            [(
                Kind::KSealedInheritorInDifferentModule,
                &["A", "<library>", "Sealed"][..],
            )],
        );
}

#[test]
fn a_local_class_cannot_extend_a_sealed_class_of_a_library() {
    let source = "fun f() { class L : «Sealed»(); class M : Open() }";
    let sealed = [(Kind::KSealedSupertypeInLocalClass, &["Sealed", "L"][..])];
    reports(LocalCheck, source, &sealed);
    // The two rules for other packages and modules don't apply there.
    using(&source.replace(['«', '»'], "")).is_clean(ListCheck);
}

#[test]
fn a_class_of_a_library_is_open_unless_its_file_says_final() {
    for source in [
        "class A : Open()",
        "class A : Sub()",
        "abstract class A : Abstract()",
        "class A : Open(), Face { override fun act() {} }",
        "class A(f: Face) : Face by f",
        "class A : Box<Int>",
    ] {
        using(source).is_clean(ListCheck);
    }
    for name in ["Final", "Kind", "Mark"] {
        let source = format!("class A : «{name}»()");
        reports(ListCheck, &source, &[(Kind::KFinalSupertype, &[name])]);
    }
}

#[test]
fn a_class_of_a_library_breaks_the_rules_of_a_supertype_list() {
    let one = |source: &str, kind, name| reports(ListCheck, source, &[(kind, &[name])]);
    one("class A : «Single»", Kind::KSingletonInSupertype, "Single");
    one(
        "class A : Open(), «Abstract»()",
        Kind::KManyClassesInSupertypeList,
        "Abstract",
    );
    one(
        "class A : Face, «Face»",
        Kind::KSupertypeAppearsTwice,
        "Face",
    );
    one(
        "class A(o: Open) : «Open» by o",
        Kind::KDelegationNotToInterface,
        "Open",
    );
    one(
        "enum class A : «Open»()",
        Kind::KClassInSupertypeForEnum,
        "Open",
    );
    one(
        "@JvmInline value class A(val i: Int) : «Open»()",
        Kind::KValueClassIllegalSupertype,
        "Open",
    );
}

#[test]
fn a_super_call_cannot_leave_out_the_defaults_of_a_library_method() {
    let calling =
        |class: &str, call: &str| using(&format!("class A : {class}() {{ fun t() {{ {call} }} }}"));
    let omitted = Kind::KSuperCallWithDefaultParameters;
    calling("Open", "super.«withDefault»()").reports_hir_marked(&SuperCheck, omitted);
    calling("Open", "super.«withVararg»(1)").reports_hir_marked(&SuperCheck, omitted);
    // The default is the overridden method's.
    calling("Sub", "super.«withDefault»()").reports_hir_marked(&SuperCheck, omitted);
    for call in [
        "super.withDefault(1)",
        "super.withVararg(1, 2)",
        "super.without(1)",
    ] {
        calling("Open", call).is_hir_clean(&SuperCheck);
    }
}

#[test]
fn a_member_of_a_library_class_limits_its_overrides() {
    let overriding = |member: &str| using(&format!("class A : Open() {{ {member} }}"));
    for (member, kind) in [
        ("override fun «last»() {}", Kind::KOverridingFinalMember),
        (
            "override fun «returning»(): String = \"\"",
            Kind::KOverrideReturnTypeMismatch,
        ),
        (
            "override val «writable»: Int = 1",
            Kind::KVarOverriddenByVal,
        ),
        (
            "override val «readOnly»: String = \"\"",
            Kind::KOverridePropertyTypeMismatch,
        ),
    ] {
        let found = {
            let case = overriding(member);
            let (db, file) = case.open();
            reported(&db, file, OverrideCheck)
        };
        let kinds: Vec<_> = found.iter().map(|report| report.0).collect();
        assert_eq!(kinds, [kind], "{member}");
    }
    for member in [
        "override fun returning(): Int = 1",
        "override var readOnly: Int = 1",
        "override var writable: Int = 1",
        "fun last(a: Int) {}",
    ] {
        overriding(member).is_clean(OverrideCheck);
    }
    overriding("override fun withDefault(a: Int) {}").is_clean(OverrideDefaultCheck);
}

#[test]
fn a_data_class_generates_over_the_members_of_a_library_class() {
    let conflict = Kind::KDataClassInheritedMemberConflict;
    reports(
        DataClassCheck,
        "data class «D»(val a: Int) : Components()",
        &[(conflict, &["component1", "Components"])],
    );
    reports(
        DataClassCheck,
        "data class ««D»»(val a: Int, val b: Int) : Components()",
        &[
            (conflict, &["component1", "Components"]),
            (conflict, &["component2", "Components"]),
        ],
    );
    reports(
        DataClassCheck,
        "data class «D»(val a: Int) : Copied",
        &[(Kind::KDataClassCopyOverrideDefaultValues, &["Copied"])],
    );
    using("data class D(val a: String) : Copied").is_clean(DataClassCheck);
}

#[test]
fn a_fun_interface_counts_the_abstract_methods_of_a_library_interface() {
    let invalid = [(Kind::KFunInterfaceInvalidMembers, &[][..])];
    reports(FunInterfaceCheck, "fun interface «F» : TwoActs", &invalid);
    reports(
        FunInterfaceCheck,
        "fun interface «F» : Face { fun more() }",
        &invalid,
    );
    for source in [
        "fun interface F : Face",
        "fun interface F : Face { override fun act() }",
        "fun interface F : TwoActs { override fun other() {} }",
    ] {
        using(source).is_clean(FunInterfaceCheck);
    }
}

#[test]
fn a_companion_object_of_a_library_superclass_answers_a_name() {
    using("class A : WithCompanion(shared) { val shared = 2 }").is_hir_clean(&AccessCheck);
    using("class A : WithCompanion(this.shared) { val shared = 2 }").is_hir_clean(&AccessCheck);
    using("class A : WithCompanion(«own») { val own = 2 }")
        .reports_hir_marked(&AccessCheck, Kind::KInstanceAccessBeforeSuperCall);
}

#[test]
fn a_change_of_the_class_path_changes_the_answer() {
    let case = kotlin("package app\nclass A : lib.Final()");
    let (mut db, file) = case.open();
    let library = install_library(&mut db);
    let count = |db: &TestDb| reported(db, file, ListCheck).len();
    assert_eq!(count(&db), 0, "the class doesn't resolve");
    set_library(&mut db, Some(&library));
    assert_eq!(count(&db), 1);
    set_library(&mut db, None);
    assert_eq!(count(&db), 0);
}
