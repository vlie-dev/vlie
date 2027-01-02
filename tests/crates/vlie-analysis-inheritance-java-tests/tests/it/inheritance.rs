// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_inheritance_java::inheritance::*;
use vlie_diagnostics::DiagnosticKind::*;

use crate::{expect, run, selected_text};

#[test]
fn explicit_record_and_enum_superclass_are_rejected() {
    for base in ["java.lang.Record", "java.lang.Enum"] {
        let source = format!("class A extends {base} {{}}");
        let found = run(InvalidSupertypeCheck, &source);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].kind, JInvalidSupertype);
        assert_eq!(selected_text(&source, &found[0]), "class");
    }
    expect(
        InvalidSupertypeCheck,
        "class Record {} class A extends Record {}",
        &[],
    );
    expect(
        InvalidSupertypeCheck,
        "record A(int value) {} enum B { X }",
        &[],
    );
    expect(InvalidSupertypeCheck, "class A extends Missing {}", &[]);
}

#[test]
fn cycles_are_reported_once_and_acyclic_edges_are_ignored() {
    for (source, root) in [
        ("class A extends A {}", "A"),
        ("class A extends B {} class B extends A {}", "A"),
        (
            "interface B extends C {} interface C extends D {} interface D extends B {}",
            "B",
        ),
    ] {
        let found = run(CyclicInheritanceCheck, source);
        assert_eq!(found.len(), 1, "{source}: {found:?}");
        assert_eq!(found[0].kind, CyclicInheritance);
        assert_eq!(found[0].args[0], root);
    }
    expect(
        CyclicInheritanceCheck,
        "interface A {} interface B extends A {} interface C extends A {} interface D extends B,C {}",
        &[],
    );
    expect(CyclicInheritanceCheck, "class A extends Missing {}", &[]);
    expect(
        CyclicInheritanceCheck,
        "class A extends A {} class B extends B {}",
        &[CyclicInheritance, CyclicInheritance],
    );
}

#[test]
fn repeated_interfaces_compare_resolved_identity() {
    let source = "package p; interface I<T> {} class A implements I<A>, p.I<A> {}";
    let found = run(RepeatedInterfaceCheck, source);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].kind, RepeatedInterface);
    assert_eq!(selected_text(source, &found[0]).trim(), "<A>");
    expect(
        RepeatedInterfaceCheck,
        "interface I {} interface J extends I,I,I {}",
        &[RepeatedInterface, RepeatedInterface],
    );
    expect(
        RepeatedInterfaceCheck,
        "interface I {} interface J {} class C implements I,J {}",
        &[],
    );
    expect(
        RepeatedInterfaceCheck,
        "class C implements Missing,Missing {}",
        &[],
    );
    expect(
        RepeatedInterfaceCheck,
        "class A {} class B {} interface I<T> {} class C implements I<A>,I<B> {}",
        &[RepeatedInterface],
    );
}

#[test]
fn class_and_interface_roles_are_enforced_at_each_clause() {
    expect(
        InterfaceRoleCheck,
        "class A {} class B implements A {}",
        &[InterfaceExpected],
    );
    expect(
        InterfaceRoleCheck,
        "interface A {} class B extends A {}",
        &[NoInterfaceExpected],
    );
    expect(
        InterfaceRoleCheck,
        "class A {} class B {} class C<T extends A & B> {}",
        &[InterfaceExpected],
    );
    expect(
        InterfaceRoleCheck,
        "class A {} interface B {} class C<T extends A & B> extends A implements B {}",
        &[],
    );
    expect(
        InterfaceRoleCheck,
        "class C extends Missing implements Other {}",
        &[],
    );
}

#[test]
fn final_classes_and_implicit_final_enums_cannot_be_extended() {
    expect(
        CannotInheritFromFinalCheck,
        "final class A {} class B extends A {}",
        &[CannotInheritFromFinal],
    );
    expect(
        CannotInheritFromFinalCheck,
        "enum A { X } class B extends A {}",
        &[CannotInheritFromFinal],
    );
    expect(
        CannotInheritFromFinalCheck,
        "enum A { X {} } class B extends A {}",
        &[],
    );
    expect(
        CannotInheritFromFinalCheck,
        "class A {} class B extends A {}",
        &[],
    );
    expect(
        CannotInheritFromFinalCheck,
        "class A extends Missing {}",
        &[],
    );
}

#[test]
fn explicit_enum_subclass_has_its_own_report_position() {
    let source = "enum E { X } class C extends E {}";
    let found = run(EnumSubclassCheck, source);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].kind, EnumSemantics);
    assert_eq!(found[0].args[0], "C");
    assert_eq!(found[0].args[1], "E");
    assert_eq!(selected_text(source, &found[0]).trim(), "E");
    assert_eq!(
        usize::from(found[0].context.as_ref().unwrap().reported_at.unwrap()),
        source.find("class").unwrap()
    );
    expect(
        EnumSubclassCheck,
        "enum E { X {} } class C extends E {}",
        &[],
    );
    expect(EnumSubclassCheck, "class A {} class C extends A {}", &[]);
}

#[test]
fn equals_needs_a_hash_implementation_beyond_object() {
    expect(
        EqualsWithoutHashCodeCheck,
        "class A { public boolean equals(Object other) { return true; } }",
        &[EqualsWithoutHashCode],
    );
    expect(
        EqualsWithoutHashCodeCheck,
        "class A { public int hashCode() { return 1; } public boolean equals(Object other) { return true; } }",
        &[],
    );
    expect(
        EqualsWithoutHashCodeCheck,
        "class P { public int hashCode() { return 1; } } class A extends P { public boolean equals(Object other) { return true; } }",
        &[],
    );
    expect(
        EqualsWithoutHashCodeCheck,
        "class A { public boolean equals(A other) { return true; } }",
        &[],
    );
    expect(
        EqualsWithoutHashCodeCheck,
        "abstract class A { public boolean equals(Object other) { return true; } }",
        &[],
    );
    expect(
        EqualsWithoutHashCodeCheck,
        "class A extends Missing { public boolean equals(Object other) { return true; } }",
        &[],
    );
    expect(
        EqualsWithoutHashCodeCheck,
        "class A { Object o = new Object() { public boolean equals(Object other) { return true; } }; }",
        &[EqualsWithoutHashCode],
    );
}

#[test]
fn cyclic_supertype_reports_follow_file_path_order_and_edits() {
    let mut db = crate::database();
    let (z, _) = db.add_file_at(
        "src/p/Z.java",
        "package p; class Z extends A {}",
        vlie_salsa::Language::Java,
    );
    let (a, _) = db.add_file_at(
        "src/p/A.java",
        "package p; class A extends Z {}",
        vlie_salsa::Language::Java,
    );
    let first = crate::check_file(&mut db, a, CyclicInheritanceCheck, &[]);
    crate::assert_kinds(&first, &[CyclicInheritance], "first file in path order");
    assert_eq!(first[0].args[0], "A");
    assert!(crate::check_file(&mut db, z, CyclicInheritanceCheck, &[]).is_empty());
    db.set_file_text(z, "package p; class Z {} ");
    assert!(crate::check_file(&mut db, a, CyclicInheritanceCheck, &[]).is_empty());
    db.set_file_text(z, "package p; class Z extends A {} ");
    assert_eq!(
        crate::check_file(&mut db, a, CyclicInheritanceCheck, &[]),
        first
    );
}

#[test]
fn qualified_nested_supertype_identity_controls_class_kind_and_finality() {
    let source = "class Outer { static class Base {} static interface Role {} } final class Base {} interface Role {} class C extends Outer.Base implements Outer.Role {}";
    expect(CannotInheritFromFinalCheck, source, &[]);
    expect(InterfaceRoleCheck, source, &[]);
    let source = "class Outer { static final class Base {} static class Role {} } class Base {} interface Role {} class C extends Outer.Base implements Outer.Role {}";
    let finality = run(CannotInheritFromFinalCheck, source);
    crate::assert_kinds(&finality, &[CannotInheritFromFinal], source);
    assert_eq!(selected_text(source, &finality[0]).trim(), "Outer.Base");
    assert_eq!(finality[0].args[0], "Base");
    let role = run(InterfaceRoleCheck, source);
    crate::assert_kinds(&role, &[InterfaceExpected], source);
    assert_eq!(selected_text(source, &role[0]).trim(), "Outer.Role");
}

#[test]
fn record_and_local_final_superclasses_are_rejected() {
    let source = "record Point() {} class FromRecord extends Point {} class Container { void m() { final class Base {} class FromLocal extends Base {} } }";
    let found = run(CannotInheritFromFinalCheck, source);
    crate::assert_kinds(
        &found,
        &[CannotInheritFromFinal, CannotInheritFromFinal],
        source,
    );
    assert_eq!(found[0].args[0], "Point");
    assert_eq!(found[1].args[0], "Base");
    assert_eq!(selected_text(source, &found[0]).trim(), "Point");
    assert_eq!(selected_text(source, &found[1]).trim(), "Base");
    expect(
        CannotInheritFromFinalCheck,
        "class Container { void m() { class Base {} class Derived extends Base {} } }",
        &[],
    );
    let local_record = "class Container { void m() { record R() {} class Derived extends R {} } }";
    expect(
        CannotInheritFromFinalCheck,
        local_record,
        &[CannotInheritFromFinal],
    );
    let nested_final = "class Container { void m() { class Outer { static final class Inner {} } class Derived extends Outer.Inner {} } }";
    expect(
        CannotInheritFromFinalCheck,
        nested_final,
        &[CannotInheritFromFinal],
    );
    let shadowed = "final class Base {} class Container { void m() { class Base {} class Derived extends Base {} } }";
    expect(CannotInheritFromFinalCheck, shadowed, &[]);
    let type_variable =
        "class Container { void m() { final class Base {} class Derived<Base> extends Base {} } }";
    expect(CannotInheritFromFinalCheck, type_variable, &[]);
}

#[test]
fn final_kotlin_source_projects_a_final_jvm_supertype() {
    let mut db = crate::database();
    let (kotlin, _) = db.add_kotlin("package p\nclass Stop\nopen class Continue");
    let source = "package p; class Closed extends Stop {} class Open extends Continue {}";
    let (java, _) = db.add_java(source);
    let found = crate::check_file(&mut db, java, CannotInheritFromFinalCheck, &[]);
    crate::assert_kinds(&found, &[CannotInheritFromFinal], source);
    assert_eq!(found[0].args[0], "Stop");
    db.set_file_text(kotlin, "package p\nopen class Stop\nopen class Continue");
    assert!(crate::check_file(&mut db, java, CannotInheritFromFinalCheck, &[]).is_empty());
}

#[test]
fn equals_warning_respects_implicit_comparator_exemption_and_cycles() {
    let mut db = crate::database();
    db.add_file_at(
        "java/util/Comparator.java",
        "package java.util; public interface Comparator<T> { int compare(T a,T b); }",
        vlie_salsa::Language::Java,
    );
    let source = "class Container { Object c = new java.util.Comparator<Container>() { public int compare(Container a,Container b) { return 0; } public boolean equals(Object other) { return true; } }; }";
    let (file, _) = db.add_java(source);
    assert!(
        crate::check_file(
            &mut db,
            file,
            EqualsWithoutHashCodeCheck,
            &[EqualsWithoutHashCode]
        )
        .is_empty()
    );
    expect(
        EqualsWithoutHashCodeCheck,
        "class Base extends Child {} class Child extends Base { public boolean equals(Object other) { return true; } }",
        &[],
    );
    let source = "class Container { void m() { class Local { public boolean equals(Object other) { return true; } } } }";
    let found = run(EqualsWithoutHashCodeCheck, source);
    crate::assert_kinds(&found, &[EqualsWithoutHashCode], source);
    assert_eq!(selected_text(source, &found[0]), "class");
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("class Local").unwrap()
    );
}

#[test]
fn binary_final_and_anonymous_superclasses_are_distinct_errors() {
    use vlie_test_mocks::{ClassFileSpec, InnerClassSpec, class_file_bytes, install_class_archive};

    let final_class = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Closed",
        access_flags: 0x0031,
        ..Default::default()
    });
    let open_class = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Open",
        ..Default::default()
    });
    let anonymous = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Outer$1",
        inner_classes: &[InnerClassSpec {
            internal_name: "p/Outer$1",
            outer_internal: None,
            inner_simple: None,
            access_flags: 0,
        }],
        ..Default::default()
    });
    let outer = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Outer",
        ..Default::default()
    });
    let mut db = crate::database();
    install_class_archive(
        &mut db,
        "binary-parents",
        &[
            ("p/Closed.class", &final_class),
            ("p/Open.class", &open_class),
            ("p/Outer.class", &outer),
            ("p/Outer$1.class", &anonymous),
        ],
    );
    let source = "class CannotExtend extends p.Closed {} class CanExtend extends p.Open {} class AnonymousChild extends p.Outer$1 {}";
    let (file, _) = db.add_java(source);
    let found = crate::check_file(&mut db, file, CannotInheritFromFinalCheck, &[]);
    crate::assert_kinds(
        &found,
        &[CannotInheritFromFinal, CannotInheritFromAnonymous],
        source,
    );
    assert_eq!(found[0].args[0], "Closed");
    assert_eq!(found[1].args[0], "Outer$1");
    assert_eq!(selected_text(source, &found[0]).trim(), "p.Closed");
    assert_eq!(selected_text(source, &found[1]).trim(), "p.Outer$1");
}

#[test]
fn binary_enum_finality_and_interface_roles_use_the_classfile_flags() {
    use vlie_test_mocks::{ClassFileSpec, class_file_bytes, install_class_archive};

    let en = class_file_bytes(&ClassFileSpec {
        internal_name: "p/PlainEnum",
        super_internal: "java/lang/Enum",
        access_flags: 0x4031,
        ..Default::default()
    });
    let iface = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Api",
        access_flags: 0x0601,
        ..Default::default()
    });
    let class = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Base",
        ..Default::default()
    });
    let mut db = crate::database();
    install_class_archive(
        &mut db,
        "kinds",
        &[
            ("p/PlainEnum.class", &en),
            ("p/Api.class", &iface),
            ("p/Base.class", &class),
        ],
    );
    let source = "class WrongEnum extends p.PlainEnum {} class WrongClass implements p.Base {} class WrongInterface extends p.Api {} class Good extends p.Base implements p.Api {}";
    let (file, _) = db.add_java(source);
    let finality = crate::check_file(&mut db, file, CannotInheritFromFinalCheck, &[]);
    crate::assert_kinds(&finality, &[CannotInheritFromFinal], source);
    assert_eq!(finality[0].args[0], "PlainEnum");
    let role = crate::check_file(&mut db, file, InterfaceRoleCheck, &[]);
    crate::assert_kinds(&role, &[InterfaceExpected, NoInterfaceExpected], source);
    assert_eq!(role[0].args[0], "Base");
    assert_eq!(role[1].args[0], "Api");
    let enum_reports = crate::check_file(&mut db, file, EnumSubclassCheck, &[]);
    crate::assert_kinds(&enum_reports, &[EnumSemantics], source);
    assert_eq!(enum_reports[0].args[1], "PlainEnum");
}

#[test]
fn a_binary_superclass_hash_implementation_satisfies_equals_contract() {
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive,
    };

    let hashed = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Hashed",
        methods: &[ClassMemberSpec {
            name: "hashCode",
            descriptor: "()I",
            access_flags: 0x0101,
            ..Default::default()
        }],
        ..Default::default()
    });
    let plain = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Plain",
        ..Default::default()
    });
    let mut db = crate::database();
    install_class_archive(
        &mut db,
        "hash-parent",
        &[("p/Hashed.class", &hashed), ("p/Plain.class", &plain)],
    );
    let source = "class Good extends p.Hashed { public boolean equals(Object o) { return true; } } class Bad extends p.Plain { public boolean equals(Object o) { return true; } }";
    let (file, _) = db.add_java(source);
    let found = crate::check_file(
        &mut db,
        file,
        EqualsWithoutHashCodeCheck,
        &[EqualsWithoutHashCode],
    );
    crate::assert_kinds(&found, &[EqualsWithoutHashCode], source);
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("class Bad").unwrap()
    );
}

#[test]
fn local_supertype_roles_and_repetition_use_lexical_class_identity() {
    let source = "class Base {} interface Invalid extends Base {} class Use { void body() { interface Action {} class Concrete {} class WrongSuperclass extends Action {} class WrongInterface implements Concrete {} class Repeat implements Action, Action {} class Good extends Concrete implements Action {} } }";
    let found = run(InterfaceRoleCheck, source);
    crate::assert_kinds(
        &found,
        &[InterfaceExpected, NoInterfaceExpected, InterfaceExpected],
        source,
    );
    assert_eq!(found[0].args[0], "Base");
    assert_eq!(found[1].args[0], "Action");
    assert_eq!(found[2].args[0], "Concrete");
    let found = run(RepeatedInterfaceCheck, source);
    crate::assert_kinds(&found, &[RepeatedInterface], source);
    assert_eq!(found[0].args[0], "Action");
    expect(
        InterfaceRoleCheck,
        "interface Action {} class Use { void body() { class Action {} class Good extends Action {} } }",
        &[],
    );
    expect(
        RepeatedInterfaceCheck,
        "class Use { void body() { interface A {} interface B {} class Nested implements A,B {} } }",
        &[],
    );
}

#[test]
fn a_local_class_cannot_explicitly_extend_platform_record_or_enum() {
    for (platform, expected) in [("java.lang.Record", "Record"), ("java.lang.Enum", "Enum")] {
        let source =
            format!("class Owner {{ void m() {{ class Local extends {platform} {{}} }} }}");
        let found = run(InvalidSupertypeCheck, &source);
        crate::assert_kinds(&found, &[JInvalidSupertype], &source);
        assert_eq!(found[0].args[1], expected);
        assert_eq!(selected_text(&source, &found[0]), "class");
        assert_eq!(
            usize::from(found[0].range.start()),
            source.find("class Local").unwrap()
        );
    }
    expect(
        InvalidSupertypeCheck,
        "class Owner { void m() { class Record {} class Local extends Record {} } }",
        &[],
    );
}

#[test]
fn source_superclass_finality_changes_revalidate_named_and_local_subclasses() {
    use vlie_analysis_semantic_context::semantic::run_semantic_checks;
    use vlie_test_mocks::TestDb;
    let mut db = TestDb::new();
    let (base, _) = db.add_java("class Base {}");
    let source = "class C extends Base {} class Host { void m(){ class Local extends Base {} } }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let check = || {
        vec![Box::new(CannotInheritFromFinalCheck)
            as Box<
                dyn vlie_analysis_semantic_context::semantic::SemanticCheck,
            >]
    };
    assert!(run_semantic_checks(db.db(), file, &check()).is_empty());
    db.set_file_text(base, "final class Base {}");
    let found = run_semantic_checks(db.db(), file, &check());
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [CannotInheritFromFinal; 2]
    );
}

#[test]
fn repeated_interface_revalidates_after_a_lexical_member_shadows_an_import() {
    let mut db = crate::database();
    db.add_java("package p; public interface I {}");
    let source = "import p.I; class Outer { class C implements I, p.I {} }";
    let (file, _) = db.add_java(source);
    let initial = crate::check_file(&mut db, file, RepeatedInterfaceCheck, &[]);
    crate::assert_kinds(&initial, &[RepeatedInterface], source);
    db.set_file_text(
        file,
        "import p.I; class Outer { interface I {} class C implements I, p.I {} }",
    );
    assert!(crate::check_file(&mut db, file, RepeatedInterfaceCheck, &[]).is_empty());
    db.set_file_text(file, source);
    assert_eq!(
        crate::check_file(&mut db, file, RepeatedInterfaceCheck, &[]),
        initial
    );
}

#[test]
fn cyclic_inheritance_detects_enclosing_member_supertypes_and_local_cycles() {
    for (source, expected_root) in [
        ("class A extends A.B { static class B {} }", "A"),
        (
            "package p; import p.Outer.Inner; class Outer extends Inner { static class Inner {} }",
            "Outer",
        ),
        ("interface I extends I.J { interface J {} }", "I"),
        ("enum E implements E.I { X; interface I {} }", "E"),
        ("record R() implements R.I { interface I {} }", "R"),
        (
            "class TwoStep extends Hop { static class Inner {} } class Hop extends TwoStep.Inner {}",
            "TwoStep",
        ),
        (
            "class Hop extends TwoStep.Inner {} class TwoStep extends Hop { static class Inner {} }",
            "TwoStep",
        ),
        ("class A extends A.B { static class B extends A {} }", "A"),
        (
            "class A extends B.Inner { static class Inner {} } class B extends A.Inner { static class Inner {} }",
            "B",
        ),
        (
            "interface A extends B.Inner { interface Inner {} } interface B extends A.Inner { interface Inner {} }",
            "B",
        ),
        (
            "class A extends B.Mid.Leaf { static class Mid { static class Leaf {} } } class B extends A.Mid.Leaf { static class Mid { static class Leaf {} } }",
            "B",
        ),
        (
            "class A extends B.Inner { static class Inner {} } class B extends C.Inner { static class Inner {} } class C extends A.Inner { static class Inner {} }",
            "B",
        ),
        (
            "class A extends C.Inner { static class Inner {} } class B extends A.Inner { static class Inner {} } class C extends B.Inner { static class Inner {} }",
            "C",
        ),
        (
            "interface A extends C.Inner, B { interface Inner {} } interface B extends A.Inner, C { interface Inner {} } interface C extends B.Inner, A { interface Inner {} }",
            "B",
        ),
        (
            "interface A extends B, C.Inner { interface Inner {} } interface B extends C, A.Inner { interface Inner {} } interface C extends A, B.Inner { interface Inner {} }",
            "B",
        ),
        (
            "interface A extends B.Inner, C { interface Inner {} } interface B extends C.Inner, A { interface Inner {} } interface C extends A.Inner, B { interface Inner {} }",
            "C",
        ),
        (
            "class A extends B.Inner {} class B { static class Inner extends A {} }",
            "A",
        ),
        (
            "class B { static class Inner extends A {} } class A extends B.Inner {}",
            "Inner",
        ),
    ] {
        let found = run(CyclicInheritanceCheck, source);
        crate::assert_kinds(&found, &[CyclicInheritance], source);
        assert_eq!(found[0].args[0], expected_root, "source: {source}");
    }

    // Four-interface overlapping direct + enclosing graph where javac reports
    // two distinct cyclic owners (`B` and `D`).
    {
        let four = "interface A extends D.Inner, B { interface Inner {} } interface B extends A.Inner, C { interface Inner {} } interface C extends B.Inner, D { interface Inner {} } interface D extends C.Inner, A { interface Inner {} }";
        let found = run(CyclicInheritanceCheck, four);
        crate::assert_kinds(&found, &[CyclicInheritance, CyclicInheritance], four);
        assert_eq!(
            found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
            ["B", "D"],
        );
    }

    // Deep inheritance chains (both acyclic and cyclic) complete iteratively
    // without overflowing the call stack (REQ-9889).
    {
        const DEPTH: usize = 512;
        let mut acyclic = String::from("class N0 {}\n");
        for i in 1..=DEPTH {
            acyclic.push_str(&format!("class N{i} extends N{} {{}}\n", i - 1));
        }
        assert!(run(CyclicInheritanceCheck, &acyclic).is_empty());

        let mut cyclic = format!("class C0 extends C{DEPTH} {{}}\n");
        for i in 1..=DEPTH {
            cyclic.push_str(&format!("class C{i} extends C{} {{}}\n", i - 1));
        }
        let found = run(CyclicInheritanceCheck, &cyclic);
        crate::assert_kinds(&found, &[CyclicInheritance], &cyclic);
        assert_eq!(found[0].args[0], "C0");
    }

    // Connected SCCs: upstream SCC (`D <-> E` reaching `X`) must never pollute
    // the cached owner verdict of downstream SCC (`Y <-> X`), regardless of
    // declaration order or cross-file edits.
    {
        let d_first = "interface D extends X, E {} interface Y extends X {} interface X extends Y {} interface E extends D {}";
        let found = run(CyclicInheritanceCheck, d_first);
        crate::assert_kinds(&found, &[CyclicInheritance, CyclicInheritance], d_first);
        assert_eq!(
            found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
            ["D", "Y"],
        );

        let y_first = "interface Y extends X {} interface X extends Y {} interface D extends X, E {} interface E extends D {}";
        let found = run(CyclicInheritanceCheck, y_first);
        crate::assert_kinds(&found, &[CyclicInheritance, CyclicInheritance], y_first);
        assert_eq!(
            found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
            ["Y", "D"],
        );

        use vlie_analysis_semantic_context::semantic::run_semantic_checks;
        use vlie_salsa::Language;
        use vlie_test_mocks::TestDb;
        let mut db = TestDb::new();
        let (file_up, _) = db.add_file_at(
            "p/Up.java",
            "package p; public interface D extends X, E {} interface E extends D {}",
            Language::Java,
        );
        let (file_down, _) = db.add_file_at(
            "p/Down.java",
            "package p; public interface Y extends X {} interface X extends Y {}",
            Language::Java,
        );
        db.seal_workspace();
        let checks = || {
            vec![Box::new(CyclicInheritanceCheck)
                as Box<
                    dyn vlie_analysis_semantic_context::semantic::SemanticCheck,
                >]
        };
        let up = run_semantic_checks(db.db(), file_up, &checks());
        let down = run_semantic_checks(db.db(), file_down, &checks());
        assert_eq!(
            up.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
            ["D"]
        );
        assert_eq!(
            down.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
            ["Y"]
        );

        db.set_file_text(
            file_up,
            "package p; public interface D extends E {} interface E extends D {}",
        );
        let down_after = run_semantic_checks(db.db(), file_down, &checks());
        assert_eq!(
            down_after
                .iter()
                .map(|d| d.args[0].as_str())
                .collect::<Vec<_>>(),
            ["Y"]
        );
    }

    // Cross-file mutual enclosing-class cycle reports once at the qualifying
    // enclosing owner completed first (`Beta`), and clears cleanly when one
    // side breaks the enclosing dependency.
    {
        use vlie_analysis_semantic_context::semantic::run_semantic_checks;
        use vlie_salsa::Language;
        use vlie_test_mocks::TestDb;

        let mut db = TestDb::new();
        let (file_a, _) = db.add_file_at(
            "a/Alpha.java",
            "package a; public class Alpha extends b.Beta.Inner { public static class Inner {} }",
            Language::Java,
        );
        let (file_b, _) = db.add_file_at(
            "b/Beta.java",
            "package b; public class Beta extends a.Alpha.Inner { public static class Inner {} }",
            Language::Java,
        );
        db.seal_workspace();
        let checks = || {
            vec![Box::new(CyclicInheritanceCheck)
                as Box<
                    dyn vlie_analysis_semantic_context::semantic::SemanticCheck,
                >]
        };
        let found_a = run_semantic_checks(db.db(), file_a, &checks());
        let found_b = run_semantic_checks(db.db(), file_b, &checks());
        assert!(
            found_a.is_empty(),
            "expected single deduplicated report on Beta, got {found_a:?}"
        );
        crate::assert_kinds(&found_b, &[CyclicInheritance], "b/Beta.java");
        assert_eq!(found_b[0].args[0], "Beta");

        // Cross-file near miss: Outer extends Base, while Base.Sub extends Outer.Inner (acyclic).
        db.set_file_text(
            file_a,
            "package a; public class Alpha extends b.Beta { public static class Inner {} }",
        );
        db.set_file_text(
            file_b,
            "package b; public class Beta { public static class Sub extends a.Alpha.Inner {} }",
        );
        assert!(run_semantic_checks(db.db(), file_a, &checks()).is_empty());
        assert!(run_semantic_checks(db.db(), file_b, &checks()).is_empty());
    }

    let locals = "class Host { void m() { class Self extends Self {} interface SelfI extends SelfI {} class OuterLocal extends OuterLocal.Inner { static class Inner {} } class Box { static class Left extends Right {} static class Right extends Left {} } } }";
    let found = run(CyclicInheritanceCheck, locals);
    crate::assert_kinds(&found, &[CyclicInheritance; 4], locals);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["Self", "SelfI", "OuterLocal", "Left"],
    );
    expect(
        CyclicInheritanceCheck,
        "class ValidOuter { static class B extends ValidOuter {} static class A extends ValidOuter.B {} void m() { class Local extends ValidOuter {} } } class Outer extends Base { static class Inner {} } class Base { static class Sub extends Outer.Inner {} } class SiblingOuter { static class W extends U {} static class U extends SiblingOuter {} }",
        &[],
    );
}

#[test]
fn repeated_interfaces_cover_type_parameter_bounds_and_ignore_non_interfaces() {
    let source = "interface I {} class A {} class B {} interface G<X> {} class C<T extends I & I, U extends G<A> & G<B>> {}";
    let found = run(RepeatedInterfaceCheck, source);
    crate::assert_kinds(&found, &[RepeatedInterface, RepeatedInterface], source);
    assert_eq!(found[0].args[0], "I");
    assert_eq!(selected_text(source, &found[0]).trim(), "I");
    assert_eq!(found[1].args[0], "G");
    assert_eq!(selected_text(source, &found[1]).trim(), "<B>");

    let local_bound =
        "class Host { void m() { interface LocalI {} class Local<T extends LocalI & LocalI> {} } }";
    let found = run(RepeatedInterfaceCheck, local_bound);
    crate::assert_kinds(&found, &[RepeatedInterface], local_bound);
    assert_eq!(found[0].args[0], "LocalI");

    expect(
        RepeatedInterfaceCheck,
        "interface I {} class C<V, T extends V & I & I> {}",
        &[],
    );
    expect(
        RepeatedInterfaceCheck,
        "class Base {} class C implements Base, Base {}",
        &[],
    );
    expect(
        RepeatedInterfaceCheck,
        "class Base {} interface J extends Base, Base {}",
        &[],
    );
    expect(
        RepeatedInterfaceCheck,
        "class Base {} class C<T extends Base & Base> {}",
        &[],
    );
}

#[test]
fn interface_role_checks_interface_extends_and_malformed_type_variable_bounds() {
    use vlie_test_mocks::{ClassFileSpec, InnerClassSpec, class_file_bytes, install_class_archive};

    let source = "interface I {} class Base {} interface BadIface extends Base {} class BadBound<T extends I & Base> {} class GoodBound<T extends Base & I> {} class Malformed<V, T extends V & Base> {} class TypeVarClause<T> extends T implements T {}";
    let found = run(InterfaceRoleCheck, source);
    crate::assert_kinds(&found, &[InterfaceExpected, InterfaceExpected], source);
    assert_eq!(found[0].args[0], "Base");
    assert_eq!(found[1].args[0], "Base");

    let anonymous = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Outer$1",
        inner_classes: &[InnerClassSpec {
            internal_name: "p/Outer$1",
            outer_internal: None,
            inner_simple: None,
            access_flags: 0,
        }],
        ..Default::default()
    });
    let outer = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Outer",
        ..Default::default()
    });
    let mut db = crate::database();
    install_class_archive(
        &mut db,
        "anon-clauses",
        &[("p/Outer.class", &outer), ("p/Outer$1.class", &anonymous)],
    );
    let clauses = "class ImplAnon implements p.Outer$1 {} interface ExtAnon extends p.Outer$1 {}";
    let (file, _) = db.add_java(clauses);
    let found = crate::check_file(&mut db, file, CannotInheritFromFinalCheck, &[]);
    crate::assert_kinds(
        &found,
        &[CannotInheritFromAnonymous, CannotInheritFromAnonymous],
        clauses,
    );
    assert!(found.iter().all(|d| d.args[0] == "Outer$1"));
}

#[test]
fn enum_subclass_check_handles_local_enums_and_sealed_constant_bodies() {
    let local_plain = "class Host { void m() { enum Plain { ONE } class Sub extends Plain {} } }";
    let enum_found = run(EnumSubclassCheck, local_plain);
    crate::assert_kinds(&enum_found, &[EnumSemantics], local_plain);
    assert_eq!(enum_found[0].args[0], "Sub");
    assert_eq!(enum_found[0].args[1], "Plain");
    let final_found = run(CannotInheritFromFinalCheck, local_plain);
    crate::assert_kinds(&final_found, &[CannotInheritFromFinal], local_plain);
    assert_eq!(final_found[0].args[0], "Plain");

    let sealed_top = "enum Shape { ROUND {} } final class Disk extends Shape {} non-sealed class OpenShape extends Shape {} class Unclosed extends Shape {}";
    let found = run(EnumSubclassCheck, sealed_top);
    crate::assert_kinds(&found, &[EnumSemantics, EnumSemantics], sealed_top);
    assert_eq!(found[0].args[0], "Disk");
    assert_eq!(found[1].args[0], "OpenShape");

    let unpermitted_locals = "enum TopSealed { ONE {} } class Host { void m() { class LocalSub extends TopSealed {} final class LocalFinal extends TopSealed {} enum LocalSealed { ONE {} } class FromLocalSealed extends LocalSealed {} } }";
    let mut db = crate::database();
    let (file, file_id) = db.add_java(unpermitted_locals);
    assert!(crate::check_file(&mut db, file, EnumSubclassCheck, &[]).is_empty());

    let mut versions = vlie_salsa::resolve_target_versions(db.db(), file_id);
    versions.java.0 = 16;
    let lv = vlie_salsa::LanguageVersions::new(db.db(), Default::default(), versions);
    db.db_mut().set_language_versions(lv);
    let pre_sealed = crate::check_file(&mut db, file, EnumSubclassCheck, &[]);
    crate::assert_kinds(&pre_sealed, &[EnumSemantics; 3], unpermitted_locals);
}

#[test]
fn invalid_supertype_reports_after_modifiers_and_ignores_interface_extends() {
    let source = "public final class SubRecord extends java.lang.Record {} @Override class SubEnum extends java.lang.Enum {} interface Bad extends java.lang.Record {}";
    let found = run(InvalidSupertypeCheck, source);
    crate::assert_kinds(&found, &[JInvalidSupertype, JInvalidSupertype], source);
    assert_eq!(&*found[0].args, ["record", "Record"]);
    assert_eq!(&*found[1].args, ["enum", "Enum"]);
    assert_eq!(selected_text(source, &found[0]), "class");
    assert_eq!(selected_text(source, &found[1]), "class");
    let role = run(InterfaceRoleCheck, source);
    crate::assert_kinds(&role, &[InterfaceExpected], source);
    assert_eq!(role[0].args[0], "Record");
}

#[test]
fn equals_without_hash_code_respects_enablement_local_superclasses_receivers_and_c_arrays() {
    let gated = "class Named { public boolean equals(Object o) { return true; } } class Anon { Object x = new Object() { public boolean equals(Object o) { return true; } }; }";
    let mut db = crate::database();
    let (file, _) = db.add_java(gated);
    assert!(crate::check_file(&mut db, file, EqualsWithoutHashCodeCheck, &[]).is_empty());
    let enabled = crate::check_file(
        &mut db,
        file,
        EqualsWithoutHashCodeCheck,
        &[EqualsWithoutHashCode],
    );
    crate::assert_kinds(
        &enabled,
        &[EqualsWithoutHashCode, EqualsWithoutHashCode],
        gated,
    );

    expect(
        EqualsWithoutHashCodeCheck,
        "enum E { ONE { public boolean equals(Object o) { return true; } }; }",
        &[],
    );
    expect(
        EqualsWithoutHashCodeCheck,
        "class TrailingArray { public boolean equals(Object o[]) { return false; } }",
        &[],
    );
    expect(
        EqualsWithoutHashCodeCheck,
        "class Varargs { public boolean equals(Object... o) { return false; } }",
        &[],
    );
    expect(
        EqualsWithoutHashCodeCheck,
        "class ReceiverBoth { public boolean equals(ReceiverBoth this, Object o) { return false; } public int hashCode(ReceiverBoth this) { return 0; } }",
        &[],
    );
    expect(
        EqualsWithoutHashCodeCheck,
        "class ReceiverOnly { public boolean equals(ReceiverOnly this, Object o) { return false; } }",
        &[EqualsWithoutHashCode],
    );
    expect(
        EqualsWithoutHashCodeCheck,
        "class NativeEquals { public native boolean equals(Object o); }",
        &[EqualsWithoutHashCode],
    );

    let local_chain = "class Host { void m() { class LocalHashed { public int hashCode() { return 1; } } class GoodLocal extends LocalHashed { public boolean equals(Object o) { return true; } } class LocalStaticHash { public static int hashCode() { return 1; } } class BadLocal extends LocalStaticHash { public boolean equals(Object o) { return true; } } } }";
    let found = run(EqualsWithoutHashCodeCheck, local_chain);
    crate::assert_kinds(&found, &[EqualsWithoutHashCode], local_chain);
    assert_eq!(
        usize::from(found[0].range.start()),
        local_chain.find("class BadLocal").unwrap()
    );
}

#[test]
fn equals_without_hash_code_revalidates_when_superclass_hash_code_changes() {
    let mut db = crate::database();
    let (parent, _) =
        db.add_java("package p; class Parent { public int hashCode() { return 1; } }");
    let source = "package p; class Child extends Parent { public boolean equals(Object o) { return true; } }";
    let (child, _) = db.add_java(source);
    assert!(
        crate::check_file(
            &mut db,
            child,
            EqualsWithoutHashCodeCheck,
            &[EqualsWithoutHashCode]
        )
        .is_empty()
    );
    db.set_file_text(
        parent,
        "package p; class Parent { public static int hashCode() { return 1; } }",
    );
    crate::assert_kinds(
        &crate::check_file(
            &mut db,
            child,
            EqualsWithoutHashCodeCheck,
            &[EqualsWithoutHashCode],
        ),
        &[EqualsWithoutHashCode],
        source,
    );
    db.set_file_text(
        parent,
        "package p; class Parent { public int hashCode(int seed) { return seed; } }",
    );
    crate::assert_kinds(
        &crate::check_file(
            &mut db,
            child,
            EqualsWithoutHashCodeCheck,
            &[EqualsWithoutHashCode],
        ),
        &[EqualsWithoutHashCode],
        source,
    );
    db.set_file_text(
        parent,
        "package p; class Parent { public int hashCode() { return 1; } }",
    );
    assert!(
        crate::check_file(
            &mut db,
            child,
            EqualsWithoutHashCodeCheck,
            &[EqualsWithoutHashCode]
        )
        .is_empty()
    );
}
