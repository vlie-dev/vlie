// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_types_java::overloads::PotentiallyAmbiguousOverloadCheck;
use vlie_diagnostics::DiagnosticKind::PotentiallyAmbiguousOverload;

use crate::{expect, run, selected_text};

const INTERFACES: &str = "interface A { void apply(int x); } interface B { void apply(int x); } interface Bi { void apply(int x,int y); }";

#[test]
fn implicit_lambda_overload_ambiguity_compares_functional_arity() {
    let source = format!("{INTERFACES} class C {{ void m(A a) {{}} void m(B b) {{}} }}");
    let found = run(PotentiallyAmbiguousOverloadCheck, &source);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, PotentiallyAmbiguousOverload);
    assert_eq!(selected_text(&source, &found[0]), "m");
    assert_eq!(
        usize::from(found[0].range.start()),
        source.rfind("m(").unwrap()
    );
    for tail in [
        "void m(A a) {} void m(Bi b) {}",
        "void m(A a) {} void m(int b) {}",
        "void m(A a) {} void n(B b) {}",
        "void m(A a) {} void m(B b,int x) {}",
    ] {
        let source = format!("{INTERFACES} class C {{ {tail} }}");
        expect(PotentiallyAmbiguousOverloadCheck, &source, &[]);
    }
}

#[test]
fn inherited_ambiguity_is_reported_once_at_the_responsible_supertype() {
    let source = format!(
        "{INTERFACES} class S {{ void m(A a) {{}} void m(B b) {{}} }} class C extends S {{}} "
    );
    let found = run(PotentiallyAmbiguousOverloadCheck, &source);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, PotentiallyAmbiguousOverload);
    assert_eq!(found[0].args[1], "S");
    assert_eq!(found[0].args[3], "S");
}

#[test]
fn overloads_with_unresolved_parameter_types_stay_undecided() {
    let source = format!("{INTERFACES} class C {{ void m(A a) {{}} void m(Missing b) {{}} }}");
    expect(PotentiallyAmbiguousOverloadCheck, &source, &[]);
}

#[test]
fn overload_pair_from_two_supertypes_reports_at_the_inheriting_class() {
    let source = format!(
        "{INTERFACES} class Parent {{ public void m(A a) {{}} }} interface Other {{ void m(B b); }} abstract class Child extends Parent implements Other {{}}"
    );
    let found = run(PotentiallyAmbiguousOverloadCheck, &source);
    crate::assert_kinds(&found, &[PotentiallyAmbiguousOverload], &source);
    assert_eq!(selected_text(&source, &found[0]), "class");
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("class Child").unwrap()
    );
    assert_eq!(found[0].args[1], "Parent");
    assert_eq!(found[0].args[3], "Other");
}

#[test]
fn suppressed_overload_does_not_consume_a_pairing_slot() {
    let source = format!(
        "{INTERFACES} interface Third {{ void apply(int x); }} class C {{ void m(A a) {{}} @SuppressWarnings(\"overloads\") void m(B b) {{}} void m(Third third) {{}} }}"
    );
    let found = run(PotentiallyAmbiguousOverloadCheck, &source);
    crate::assert_kinds(&found, &[PotentiallyAmbiguousOverload], &source);
    assert_eq!(found[0].args[0], "m(Third)");
    assert_eq!(found[0].args[2], "m(A)");
    assert_eq!(
        usize::from(found[0].range.start()),
        source.rfind("m(").unwrap()
    );
}

#[test]
fn local_and_anonymous_classes_can_introduce_overload_ambiguity() {
    let source = format!(
        "{INTERFACES} class C {{ void body() {{ class Local {{ void m(A a) {{}} void m(B b) {{}} }} }} }}"
    );
    let found = run(PotentiallyAmbiguousOverloadCheck, &source);
    crate::assert_kinds(&found, &[PotentiallyAmbiguousOverload], &source);
    assert_eq!(selected_text(&source, &found[0]), "m");
    let source = format!(
        "{INTERFACES} class C {{ Object value = new Object() {{ void m(A a) {{}} void m(B b) {{}} }}; }}"
    );
    let found = run(PotentiallyAmbiguousOverloadCheck, &source);
    crate::assert_kinds(&found, &[PotentiallyAmbiguousOverload], &source);
    assert_eq!(selected_text(&source, &found[0]), "m");
}

#[test]
fn overload_lint_reacts_to_config_and_functional_interface_edits() {
    let mut db = crate::database();
    db.add_java("interface A { void apply(int n); }");
    let (b, _) = db.add_java("interface B { void apply(int n); }");
    let source = "class C { void m(A a) {} void m(B b) {} }";
    let (file, _) = db.add_java(source);
    assert!(crate::check_file(&mut db, file, PotentiallyAmbiguousOverloadCheck, &[]).is_empty());
    let finding = crate::check_file(
        &mut db,
        file,
        PotentiallyAmbiguousOverloadCheck,
        &[PotentiallyAmbiguousOverload],
    );
    crate::assert_kinds(&finding, &[PotentiallyAmbiguousOverload], source);
    db.set_file_text(b, "interface B { void apply(int n,int m); }");
    assert!(
        crate::check_file(
            &mut db,
            file,
            PotentiallyAmbiguousOverloadCheck,
            &[PotentiallyAmbiguousOverload]
        )
        .is_empty()
    );
}

#[test]
fn binary_functional_interface_signatures_participate_in_overload_pairing() {
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive,
    };

    let a = class_file_bytes(&ClassFileSpec {
        internal_name: "p/A",
        access_flags: 0x0601,
        methods: &[ClassMemberSpec {
            name: "apply",
            descriptor: "(I)V",
            access_flags: 0x0401,
            ..Default::default()
        }],
        ..Default::default()
    });
    let b = class_file_bytes(&ClassFileSpec {
        internal_name: "p/B",
        access_flags: 0x0601,
        methods: &[ClassMemberSpec {
            name: "apply",
            descriptor: "(I)V",
            access_flags: 0x0401,
            ..Default::default()
        }],
        ..Default::default()
    });
    let bi = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Bi",
        access_flags: 0x0601,
        methods: &[ClassMemberSpec {
            name: "apply",
            descriptor: "(II)V",
            access_flags: 0x0401,
            ..Default::default()
        }],
        ..Default::default()
    });
    let mut db = crate::database();
    install_class_archive(
        &mut db,
        "functional-overloads",
        &[("p/A.class", &a), ("p/B.class", &b), ("p/Bi.class", &bi)],
    );
    let source =
        "class C { void m(p.A a) {} void m(p.B b) {} void n(p.A a) {} void n(p.Bi bi) {} }";
    let (file, _) = db.add_java(source);
    let found = crate::check_file(
        &mut db,
        file,
        PotentiallyAmbiguousOverloadCheck,
        &[PotentiallyAmbiguousOverload],
    );
    crate::assert_kinds(&found, &[PotentiallyAmbiguousOverload], source);
    assert_eq!(found[0].args[0], "m(B)");
    assert_eq!(found[0].args[2], "m(A)");
}

#[test]
fn overload_varargs_are_expanded_to_the_other_signature_arity() {
    for (tail, expected) in [
        ("void m(A... a) {} void m(B b1,B b2) {}", true),
        ("void m(A... a) {} void m(Bi b1,Bi b2) {}", false),
        ("void m(A a1,A a2) {} void m(B... b) {}", true),
        ("void m(A[] a) {} void m(B b1,B b2) {}", false),
    ] {
        let source = format!("{INTERFACES} class C {{ {tail} }}");
        let found = run(PotentiallyAmbiguousOverloadCheck, &source);
        crate::assert_kinds(
            &found,
            if expected {
                &[PotentiallyAmbiguousOverload]
            } else {
                &[]
            },
            &source,
        );
        if expected {
            assert_eq!(
                usize::from(found[0].range.start()),
                source.rfind("m(").unwrap()
            );
        }
    }
}

#[test]
fn overload_ambiguity_can_first_appear_in_a_specialized_subclass() {
    let source = format!(
        "{INTERFACES} class Parent<T> {{ void m(T t) {{}} void m(B b) {{}} }} class Child extends Parent<A> {{}} class Other extends Parent<Bi> {{}}"
    );
    let found = run(PotentiallyAmbiguousOverloadCheck, &source);
    crate::assert_kinds(&found, &[PotentiallyAmbiguousOverload], &source);
    assert_eq!(selected_text(&source, &found[0]), "class");
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("class Child").unwrap()
    );
}

#[test]
fn overload_ambiguity_revalidates_when_binary_functional_arity_changes() {
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive,
    };
    let mut db = crate::database();
    db.add_java("package p; public interface A { void apply(int x); }");
    let source = "class C { void m(p.A a) {} void m(p.B b) {} }";
    let (file, _) = db.add_java(source);
    for (descriptor, expected) in [
        ("(I)V", &[PotentiallyAmbiguousOverload][..]),
        ("(II)V", &[][..]),
        ("(I)V", &[PotentiallyAmbiguousOverload][..]),
    ] {
        let bytes = class_file_bytes(&ClassFileSpec {
            internal_name: "p/B",
            access_flags: 0x0601,
            methods: &[ClassMemberSpec {
                name: "apply",
                descriptor,
                access_flags: 0x0401,
                ..Default::default()
            }],
            ..Default::default()
        });
        install_class_archive(&mut db, "functional-edit", &[("p/B.class", &bytes)]);
        crate::assert_kinds(
            &crate::check_file(
                &mut db,
                file,
                PotentiallyAmbiguousOverloadCheck,
                &[PotentiallyAmbiguousOverload],
            ),
            expected,
            source,
        );
    }
}

#[test]
fn enum_interface_record_and_enum_constant_body_declarations_report_overload_ambiguity() {
    let inherited_setup = format!(
        "{INTERFACES} interface Left {{ void m(A a); }} interface Right {{ void m(B b); }}"
    );
    for (decl, keyword) in [
        ("interface Child extends Left, Right {}", "interface"),
        (
            "enum Child implements Left, Right { ONE; public void m(A a) {} public void m(B b) {} }",
            "m",
        ),
        (
            "abstract class Host { record Child() implements Left, Right { public void m(A a) {} public void m(B b) {} } }",
            "m",
        ),
    ] {
        let source = format!("{inherited_setup} {decl}");
        let found = run(PotentiallyAmbiguousOverloadCheck, &source);
        crate::assert_kinds(&found, &[PotentiallyAmbiguousOverload], &source);
        assert_eq!(selected_text(&source, &found[0]), keyword);
    }

    // Local enum and enum constant anonymous class body.
    let constant_body = format!(
        "{INTERFACES} enum E {{ ONE {{ void m(A a) {{}} void m(B b) {{}} }}; }} class Host {{ void f() {{ enum LocalEnum {{ ITEM; void k(A a) {{}} void k(B b) {{}} }} }} }}"
    );
    let found = run(PotentiallyAmbiguousOverloadCheck, &constant_body);
    crate::assert_kinds(
        &found,
        &[PotentiallyAmbiguousOverload, PotentiallyAmbiguousOverload],
        &constant_body,
    );
    assert!(found.iter().any(|d| d.args[1] == "<anonymous E>"));
}

#[test]
fn void_and_value_returning_sams_and_static_plus_instance_overloads_are_ambiguous() {
    let source = "interface Action { void apply(int x); } interface Producer { Integer apply(int x); } class C { void m(Action a) {} void m(Producer p) {} static void s(Action a) {} void s(Producer p) {} }";
    let found = run(PotentiallyAmbiguousOverloadCheck, source);
    crate::assert_kinds(
        &found,
        &[PotentiallyAmbiguousOverload, PotentiallyAmbiguousOverload],
        source,
    );
}

#[test]
fn incomplete_supertype_closure_and_unreadable_supertype_members_stay_silent() {
    let broken_super = format!(
        "{INTERFACES} class Broken extends Missing {{ void m(A a) {{}} void m(B b) {{}} }}"
    );
    expect(PotentiallyAmbiguousOverloadCheck, &broken_super, &[]);

    let unreadable_parent = format!(
        "{INTERFACES} class Parent {{ void m(Missing x) {{}} }} class Child extends Parent {{ void m(A a) {{}} void m(B b) {{}} }}"
    );
    expect(PotentiallyAmbiguousOverloadCheck, &unreadable_parent, &[]);
}

#[test]
fn overriding_one_overload_and_duplicate_or_malformed_declarations_preserve_member_pairing() {
    let override_case = format!(
        "{INTERFACES} class Parent {{ void m(A a) {{}} }} class Child extends Parent {{ @Override void m(A a) {{}} void m(B b) {{}} }}"
    );
    let found = run(PotentiallyAmbiguousOverloadCheck, &override_case);
    crate::assert_kinds(&found, &[PotentiallyAmbiguousOverload], &override_case);
    assert_eq!(found[0].args[1], "Child");
    assert_eq!(found[0].args[3], "Child");

    // Duplicate class declaration in the same file skips the non-owning node, and nameless recovery methods do not shift ordinals.
    let recovery = format!(
        "{INTERFACES} class {} class Dup {{}} class Dup {{ void m(A a) {{}} void m(B b) {{}} }} class Holder {{ Object anon = new Object() {{ void (int broken) {{}} void m(A a) {{}} void m(B b) {{}} }}; }}",
        "{}"
    );
    let found = run(PotentiallyAmbiguousOverloadCheck, &recovery);
    crate::assert_kinds(&found, &[PotentiallyAmbiguousOverload], &recovery);
    assert_eq!(found[0].args[1], "<anonymous Object>");
}

#[test]
fn varargs_and_nested_owners_format_diagnostic_arguments() {
    let source = format!(
        "{INTERFACES} class Outer {{ class Inner {{ void m(A a1, A a2) {{}} void m(B... bs) {{}} }} }}"
    );
    let found = run(PotentiallyAmbiguousOverloadCheck, &source);
    crate::assert_kinds(&found, &[PotentiallyAmbiguousOverload], &source);
    assert_eq!(found[0].args[0], "m(B...)");
    assert_eq!(found[0].args[1], "Outer.Inner");
    assert_eq!(found[0].args[2], "m(A, A)");
    assert_eq!(found[0].args[3], "Outer.Inner");
}

#[test]
fn javac_overloads_xlint_flag_and_disabled_visitor_hooks_control_execution() {
    use std::sync::Arc;
    use vlie_analysis_semantic_context::semantic::SemanticCheck;
    use vlie_salsa::{CompilerOptions, JavacOptions};

    assert_eq!(
        PotentiallyAmbiguousOverloadCheck.name(),
        "PotentiallyAmbiguousOverloadCheck"
    );
    assert_eq!(
        PotentiallyAmbiguousOverloadCheck.codes(),
        &[PotentiallyAmbiguousOverload]
    );

    let mut db = crate::database();
    let source = format!(
        "{INTERFACES} class C {{ void m(A a) {{}} void m(B b) {{}} Object anon = new Object() {{ void k(A a) {{}} void k(B b) {{}} }}; }}"
    );
    let (file, _) = db.add_java(&source);
    crate::check_disabled_visitor(&mut db, file, &PotentiallyAmbiguousOverloadCheck);

    for (flag, expected) in [
        (
            "-Xlint:overloads",
            &[PotentiallyAmbiguousOverload, PotentiallyAmbiguousOverload][..],
        ),
        ("-Xlint:-overloads", &[]),
    ] {
        let options = CompilerOptions::new(
            db.db(),
            Default::default(),
            Default::default(),
            Arc::new(JavacOptions::parse(&[flag.into()])),
            Default::default(),
            Arc::default(),
        );
        db.db_mut().set_compiler_options(options);
        crate::assert_kinds(
            &crate::check_file(&mut db, file, PotentiallyAmbiguousOverloadCheck, &[]),
            expected,
            &source,
        );
    }
}
