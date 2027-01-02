// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::support::cases;
use vlie_analysis_declarations_java::class_kind::*;
use vlie_diagnostics::DiagnosticKind as K;

#[test]
fn record_components_cannot_take_object_no_argument_method_names() {
    for name in [
        "clone",
        "finalize",
        "getClass",
        "hashCode",
        "notify",
        "notifyAll",
        "toString",
        "wait",
    ] {
        let source = format!("record R(int {name}) {{}}");
        cases(
            InvalidRecordComponentCheck,
            &[(&source, &[K::InvalidRecordComponent])],
        );
    }
    cases(
        InvalidRecordComponentCheck,
        &[
            ("record R(int equals, int value) {}", &[]),
            ("class R { int hashCode; }", &[]),
        ],
    );
}

#[test]
fn explicit_record_accessors_must_match_component_type_and_be_public() {
    cases(
        RecordMemberCheck,
        &[
            ("record R(int x) { public int x() { return x; } }", &[]),
            (
                "record R(int x) { int x() { return x; } }",
                &[K::InvalidRecordAccessor],
            ),
            (
                "record R(int x) { public long x() { return x; } }",
                &[K::InvalidRecordAccessor],
            ),
            ("record R(int x) { int x(int other) { return x; } }", &[]),
            ("record R(int x) {}", &[]),
        ],
    );
}

#[test]
fn record_constructor_delegation_and_canonical_names() {
    cases(
        RecordMemberCheck,
        &[
            ("record R(int x) { R(int x) { this.x = x; } }", &[]),
            (
                "record R(int x) { R(int y) { this.x = y; } }",
                &[K::CanonicalConstructorParameterNames],
            ),
            ("record R(int x) { R() { this(0); } }", &[]),
            (
                "record R(int x) { R() {} }",
                &[K::NonCanonicalConstructorWithoutDelegation],
            ),
        ],
    );
}

#[test]
fn implicit_class_requires_a_launchable_main() {
    cases(
        ImplicitClassMainCheck,
        &[
            ("void main() {}", &[]),
            (
                "int answer() { return 42; }",
                &[K::ImplicitClassWithoutMain],
            ),
            ("int main() { return 42; }", &[K::ImplicitClassWithoutMain]),
            ("class Explicit { void other() {} }", &[]),
        ],
    );
}

#[test]
fn permits_entries_must_be_unique_direct_subtypes() {
    cases(
        InvalidPermitsClauseCheck,
        &[
            (
                "class A permits B {} class B extends A {}",
                &[K::PermitsClauseOnUnsealedType],
            ),
            (
                "sealed class A permits B {} final class B extends A {}",
                &[],
            ),
            (
                "sealed class A permits B, B {} final class B extends A {}",
                &[K::PermitsEntryDuplicated],
            ),
            ("sealed class A permits A {}", &[K::PermitsSelf]),
            (
                "sealed class A permits B {} final class B {}",
                &[K::PermitsNonSubtype],
            ),
            ("sealed class A permits Missing {}", &[]),
        ],
    );
}

#[test]
fn sealed_structure_requires_subtypes_and_closed_permitted_declarations() {
    cases(
        SealedStructureCheck,
        &[
            ("sealed interface A {}", &[K::SealedTypeWithoutSubtypes]),
            ("sealed interface A {} final class B implements A {}", &[]),
            (
                "sealed interface A permits B {} class B implements A {}",
                &[K::PermittedSubtypeNotClosed],
            ),
            (
                "sealed interface A permits B {} non-sealed class B implements A {}",
                &[],
            ),
            (
                "non-sealed interface A {}",
                &[K::NonSealedWithoutSealedSupertype],
            ),
            ("non-sealed interface A extends Missing {}", &[]),
        ],
    );
}

#[test]
fn enum_finalizer_is_forbidden_but_overloads_are_allowed() {
    cases(
        LocalAndEnumClassRulesCheck,
        &[
            (
                "enum E { A; protected void finalize() {} }",
                &[K::EnumDeclaresFinalize],
            ),
            ("enum E { A; void finalize(int x) {} }", &[]),
            ("class E { protected void finalize() {} }", &[]),
            (
                "sealed interface A permits B {} final class B implements A { void f() { class C implements A {} } }",
                &[K::LocalClassExtendsSealed],
            ),
            (
                "interface A {} class B { void f() { class C implements A {} } }",
                &[],
            ),
        ],
    );
}

#[test]
fn sealed_type_rejects_an_unlisted_direct_subtype() {
    cases(
        IllegalSealedSubtypeCheck,
        &[
            (
                "sealed interface A permits B {} final class B implements A {} final class C implements A {}",
                &[K::IllegalSealedSubtype],
            ),
            (
                "sealed interface A permits B {} non-sealed class B implements A {} final class C extends B {}",
                &[],
            ),
            ("interface A {} final class B implements A {}", &[]),
        ],
    );
}

#[test]
fn launcher_parameter_uses_resolved_string_identity_and_complete_array_type() {
    use crate::support::{assert_kinds, run};
    use vlie_test_mocks::TestDb;
    for (source, expected) in [
        ("void main(String[] args) {}", &[][..]),
        ("void main(java.lang.String... args) {}", &[][..]),
        ("void main(String args[]) {}", &[][..]),
        (
            "void main(String[][] args) {}",
            &[K::ImplicitClassWithoutMain][..],
        ),
        (
            "void main(String args) {}",
            &[K::ImplicitClassWithoutMain][..],
        ),
        (
            "class String {} void main(String[] args) {}",
            &[K::ImplicitClassWithoutMain][..],
        ),
        (
            "class String {} void main(java.lang.String[] args) {}",
            &[][..],
        ),
        (
            "<String> void main(String[] args) {}",
            &[K::ImplicitClassWithoutMain][..],
        ),
        ("void main(Missing[] args) {}", &[][..]),
    ] {
        let (mut db, file) = TestDb::single_java(source);
        db.add_java("package java.lang; public final class String {}");
        db.seal_workspace();
        assert_kinds(&run(&db, file, ImplicitClassMainCheck), expected, source);
    }
}

#[test]
fn canonical_constructor_reports_the_first_violated_rule() {
    cases(
        RecordMemberCheck,
        &[
            (
                "public record R(int x) { R(int x) { this.x = x; } }",
                &[K::CanonicalConstructorLessAccess],
            ),
            (
                "record R(int x) { <T> R(int x) { this.x = x; } }",
                &[K::CanonicalConstructorTypeParameters],
            ),
            (
                "record R(int x) { R(int x) throws E { this.x = x; } }",
                &[K::CanonicalConstructorThrows],
            ),
            (
                "record R(int x) { R(int x) { super(); this.x = x; } }",
                &[K::CanonicalConstructorInvokesConstructor],
            ),
            (
                "record R(int x) { R { return; } }",
                &[K::CompactConstructorReturns],
            ),
            (
                "record R(int x) { R { Runnable r = () -> { return; }; } }",
                &[],
            ),
            (
                "class Box<T> {} record R(Box<R> x) { R(Box<Box<R>> x) { this.x = null; } }",
                &[K::CanonicalConstructorParameterTypes],
            ),
            (
                "public record R(int x) { private <T> R(int x) throws E { this.x = x; } }",
                &[K::CanonicalConstructorLessAccess],
            ),
        ],
    );
}

#[test]
fn canonical_constructor_requires_same_variable_arity_as_record_components() {
    cases(
        RecordMemberCheck,
        &[
            (
                "record R(int... values) { R(int... values) { this.values=values; } }",
                &[],
            ),
            (
                "record R(int... values) { R(int[] values) { this.values=values; } }",
                &[K::CanonicalConstructorParameterTypes],
            ),
            (
                "record R(int[] values) { R(int... values) { this.values=values; } }",
                &[K::CanonicalConstructorParameterTypes],
            ),
            (
                "record R(int[] values) { R(int values[]) { this.values=values; } }",
                &[],
            ),
        ],
    );
}

#[test]
fn local_sealed_supertype_rule_distinguishes_interfaces_records_and_enums() {
    let source = "sealed interface S permits A {} final class A implements S { void f() { interface Local extends S {} record R() implements S {} enum E implements S { V } class C implements S {} S anon = new S() {}; } }";
    let (mut db, file) = vlie_test_mocks::TestDb::single_java(source);
    db.seal_workspace();
    let local = crate::support::run(&db, file, LocalAndEnumClassRulesCheck);
    crate::support::assert_kinds(&local, &[K::LocalClassExtendsSealed; 4], source);
    assert_eq!(
        local
            .iter()
            .map(|d| crate::support::diagnostic_text(source, d).trim())
            .collect::<Vec<_>>(),
        ["interface Local", "record R", "class C", "{}"]
    );
    let named = crate::support::run(&db, file, IllegalSealedSubtypeCheck);
    crate::support::assert_kinds(&named, &[K::IllegalSealedSubtype], source);
    assert_eq!(named[0].args[0], "E");
}

#[test]
fn named_records_and_enums_must_be_permitted_by_their_sealed_superinterface() {
    cases(
        IllegalSealedSubtypeCheck,
        &[
            (
                "sealed interface S permits Allowed {} final class Allowed implements S {} record R() implements S {}",
                &[K::IllegalSealedSubtype],
            ),
            (
                "sealed interface S permits Allowed {} final class Allowed implements S {} enum E implements S { V }",
                &[K::IllegalSealedSubtype],
            ),
            (
                "sealed interface S permits R,E {} record R() implements S {} enum E implements S { V }",
                &[],
            ),
            (
                "sealed interface S {} record R() implements S {} enum E implements S { V }",
                &[],
            ),
            (
                "class Shape {} class Shapes extends Shape { sealed class Shape permits Square {} final class Square extends Shape {} }",
                &[],
            ),
            (
                "sealed interface S permits Outer.R, Outer.E {} class Outer { record R() implements S {} enum E implements S { V } }",
                &[],
            ),
        ],
    );
}

#[test]
fn sealed_inheritance_reports_the_first_unpermitted_supertype_at_each_declaration() {
    use crate::support::{assert_kinds, run};
    use vlie_test_mocks::TestDb;

    let source = "sealed interface S permits A {} sealed interface T permits A {} final class A implements S,T { void f() { interface Local extends S,T {} enum E implements T,S { V } } } final class C implements S,T {}";
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    let local = run(&db, file, LocalAndEnumClassRulesCheck);
    assert_kinds(&local, &[K::LocalClassExtendsSealed], source);
    assert_eq!(local[0].args[0], "S");
    let named = run(&db, file, IllegalSealedSubtypeCheck);
    assert_kinds(&named, &[K::IllegalSealedSubtype; 2], source);
    assert_eq!(
        named
            .iter()
            .map(|d| (d.args[0].as_str(), d.args[1].as_str()))
            .collect::<Vec<_>>(),
        [("E", "T"), ("C", "S")]
    );
}

#[test]
fn sealed_classfile_permissions_follow_release_and_classpath_edits() {
    use crate::support::{assert_kinds, run, set_release};
    use vlie_core::{JavaVersion, TargetVersions};
    use vlie_salsa::LanguageVersions;
    use vlie_test_mocks::{ClassFileSpec, TestDb, class_file_bytes, install_class_archive};

    let source = "package p; final class Allowed implements S {} final class Other implements S { void f() { class Local implements S {} } }";
    let (mut db, file) = TestDb::single_java(source);
    let sealed = |permitted| {
        class_file_bytes(&ClassFileSpec {
            internal_name: "p/S",
            access_flags: 0x0601,
            major: 61,
            permitted_subclasses: permitted,
            ..Default::default()
        })
    };
    let original = sealed(Some(&["p/Allowed"]));
    install_class_archive(&mut db, "sealed-library", &[("p/S.class", &original)]);
    db.seal_workspace();
    set_release(&mut db, JavaVersion(17));
    let named = run(&db, file, IllegalSealedSubtypeCheck);
    assert_kinds(&named, &[K::IllegalSealedSubtype], source);
    assert_eq!(named[0].args[0], "Other");
    assert_kinds(
        &run(&db, file, LocalAndEnumClassRulesCheck),
        &[K::LocalClassExtendsSealed],
        source,
    );

    set_release(&mut db, JavaVersion(16));
    assert_kinds(
        &run(&db, file, IllegalSealedSubtypeCheck),
        &[K::IllegalSealedSubtype],
        source,
    );
    let source_16 = LanguageVersions::new(
        db.db(),
        Default::default(),
        TargetVersions {
            java: JavaVersion(16),
            java_compiler: JavaVersion(27),
            ..Default::default()
        },
    );
    db.db_mut().set_language_versions(source_16);
    assert!(run(&db, file, IllegalSealedSubtypeCheck).is_empty());
    assert!(run(&db, file, LocalAndEnumClassRulesCheck).is_empty());
    set_release(&mut db, JavaVersion(17));
    let changed = sealed(Some(&["p/Allowed", "p/Other"]));
    install_class_archive(&mut db, "sealed-library", &[("p/S.class", &changed)]);
    assert!(run(&db, file, IllegalSealedSubtypeCheck).is_empty());
    assert_kinds(
        &run(&db, file, LocalAndEnumClassRulesCheck),
        &[K::LocalClassExtendsSealed],
        source,
    );
    let unsealed = sealed(None);
    install_class_archive(&mut db, "sealed-library", &[("p/S.class", &unsealed)]);
    assert!(run(&db, file, LocalAndEnumClassRulesCheck).is_empty());
}

#[test]
fn record_member_signatures_include_enclosing_instance_type_arguments() {
    let prefix = "class Box<T> { class Member<U> {} class Plain {} } class Left {} class Right {} ";
    for (record, expected) in [
        (
            "record R(Box<Left>.Member<Left> x) { public Box<Right>.Member<Left> x() {return null;} }",
            &[K::InvalidRecordAccessor][..],
        ),
        (
            "record R(Box<Left>.Plain x) { public Box<Right>.Plain x() {return null;} }",
            &[K::InvalidRecordAccessor][..],
        ),
        (
            "record R(Box<Left>.Member<Left> x) { R(Box<Right>.Member<Left> x) {this.x=null;} }",
            &[K::CanonicalConstructorParameterTypes][..],
        ),
        (
            "record R(Box<Left>.Member<Left> x) { public Box<Left>.Member<Right> x() {return null;} }",
            &[K::InvalidRecordAccessor][..],
        ),
        (
            "record R(Box<Left>.Member<Left> x) { public Box<Left>.Member<Left> x() {return x;} }",
            &[][..],
        ),
        (
            "record R(Box<Left>.Plain x) { R(Box<Left>.Plain x) {this.x=x;} }",
            &[][..],
        ),
        (
            "class Child extends Box<Left> {} record R(Box<Left>.Member<Right> x) { public Child.Member<Right> x() {return null;} }",
            &[][..],
        ),
    ] {
        let source = format!("{prefix}{record}");
        cases(RecordMemberCheck, &[(&source, expected)]);
    }
}

#[test]
fn record_member_signatures_include_enclosing_type_variable_identity() {
    let prefix = "class Box<T> { class Member<U> {} class Plain {} } ";
    for (record, expected) in [
        (
            "record R<T,U>(Box<T>.Plain x) { public Box<U>.Plain x() {return null;} }",
            &[K::InvalidRecordAccessor][..],
        ),
        (
            "record R<T,U>(Box<T>.Member<U> x) { R(Box<U>.Member<U> x) {this.x=null;} }",
            &[K::CanonicalConstructorParameterTypes][..],
        ),
        (
            "record R<T,U>(Box<T>.Plain x) { public Box<T>.Plain x() {return x;} }",
            &[][..],
        ),
        (
            "record R<T,U>(Box<T>.Member<U> x) { R(Box<T>.Member<U> x) {this.x=x;} }",
            &[][..],
        ),
        ("record R<T>(T x) { R(T x) {this.x=x;} }", &[][..]),
    ] {
        let source = format!("{prefix}{record}");
        cases(RecordMemberCheck, &[(&source, expected)]);
    }
}

#[test]
fn record_exact_type_comparison_treats_unbounded_object_wildcards_as_equal() {
    use crate::support::{assert_kinds, run};
    use vlie_test_mocks::TestDb;
    for (component, accessor, expected) in [
        ("Box<?> x", "Box<? extends Object>", &[][..]),
        ("Box<? extends java.lang.Object> x", "Box<?>", &[][..]),
        (
            "Box<? super Object> x",
            "Box<?>",
            &[K::InvalidRecordAccessor][..],
        ),
        ("Box<Box<?>> x", "Box<Box<? extends Object>>", &[][..]),
        (
            "Box<? extends Object[]> x",
            "Box<?>",
            &[K::InvalidRecordAccessor][..],
        ),
    ] {
        let source = format!(
            "class Box<T> {{}} record R({component}) {{ public {accessor} x() {{return null;}} }}"
        );
        let (mut db, file) = TestDb::single_java(&source);
        db.add_java("package java.lang; public class Object {}");
        db.seal_workspace();
        assert_kinds(&run(&db, file, RecordMemberCheck), expected, &source);
    }
}

#[test]
fn record_signature_annotations_and_trivia_do_not_change_written_types() {
    cases(
        RecordMemberCheck,
        &[
            (
                "@interface A {} record R(int @A [] values) { public int[] values() {return values;} }",
                &[],
            ),
            (
                "@interface A {} class Box<T> {} record R(Box<@A Missing> value) { public Box<Missing> value() {return value;} }",
                &[],
            ),
            (
                "record R(Missing /* comment */ [] value) { R(Missing[] value) {this.value=value;} }",
                &[],
            ),
            (
                "@interface A {} record R(int @A [] values) { R(int[] values) {this.values=values;} }",
                &[],
            ),
        ],
    );
}

#[test]
fn record_accessors_and_enum_finalizers_exclude_explicit_receivers() {
    cases(
        RecordMemberCheck,
        &[
            (
                "record R(int value) { public int value(R this) {return value;} }",
                &[],
            ),
            (
                "record R(int value) { public long value(R this) {return value;} }",
                &[K::InvalidRecordAccessor],
            ),
            (
                "record R(int value) { int value(R this) {return value;} }",
                &[K::InvalidRecordAccessor],
            ),
            (
                "record R(int value) { int value(R this,int n) {return n;} }",
                &[],
            ),
        ],
    );
    cases(
        LocalAndEnumClassRulesCheck,
        &[
            (
                "enum E { ONE; protected void finalize(E this) {} }",
                &[K::EnumDeclaresFinalize],
            ),
            ("enum E { ONE; void finalize(E this,int n) {} }", &[]),
        ],
    );
}

#[test]
fn record_accessor_conditions_check_static_generic_throws_and_visibility() {
    cases(
        RecordMemberCheck,
        &[
            (
                "record R(int x) { public static int x() {return 1;} }",
                &[K::InvalidRecordAccessor],
            ),
            (
                "record R(int x) { public <T> int x() {return x;} }",
                &[K::InvalidRecordAccessor],
            ),
            (
                "record R(int x) { public int x() throws Missing {return x;} }",
                &[K::InvalidRecordAccessor],
            ),
            (
                "record R(int x) { protected int x() {return x;} }",
                &[K::InvalidRecordAccessor],
            ),
            (
                "record R(int x) { private int x(int other) {return other;} public int x() {return x;} }",
                &[],
            ),
        ],
    );
}

#[test]
fn record_member_signature_tracks_changes_to_an_inherited_outer_type() {
    use crate::support::{assert_kinds, run};
    use vlie_test_mocks::TestDb;
    let mut db = TestDb::new();
    db.add_java("class Box<T> { class Member<U> {} } class Left {} class Right {}");
    let (parent, _) = db.add_java("class Child extends Box<Left> {}");
    let source =
        "record R(Box<Left>.Member<Right> x) { public Child.Member<Right> x() {return null;} }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    assert!(run(&db, file, RecordMemberCheck).is_empty());
    db.set_file_text(parent, "class Child extends Box<Right> {}");
    assert_kinds(
        &run(&db, file, RecordMemberCheck),
        &[K::InvalidRecordAccessor],
        source,
    );
    db.set_file_text(parent, "class Child extends Box<Left> {}");
    assert!(run(&db, file, RecordMemberCheck).is_empty());
}
