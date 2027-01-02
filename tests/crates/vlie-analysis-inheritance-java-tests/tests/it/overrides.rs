// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_inheritance_java::inheritance::*;
use vlie_diagnostics::DiagnosticKind::*;

use crate::{expect, run, selected_text};

#[test]
fn override_annotations_respect_static_methods_and_annotation_identity() {
    let source = "class C { @Override static void m() {} }";
    let found = run(NotAnOverrideCheck, source);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].kind, StaticMethodAnnotatedOverride);
    assert_eq!(selected_text(source, &found[0]).trim(), "@Override");
    expect(
        NotAnOverrideCheck,
        "@interface Override {} class C { @Override static void m() {} }",
        &[],
    );
    expect(
        NotAnOverrideCheck,
        "class C { @Override void missing() {} }",
        &[NotAnOverride],
    );
    expect(
        NotAnOverrideCheck,
        "class A { void m() {} } class C extends A { @Override void m() {} }",
        &[],
    );
    expect(
        NotAnOverrideCheck,
        "class C extends Missing { @Override void m() {} }",
        &[],
    );
    expect(
        NotAnOverrideCheck,
        "record R(int x) { @Override public int x() { return x; } }",
        &[],
    );
    expect(
        NotAnOverrideCheck,
        "class C { @Override public int hashCode() { return 0; } }",
        &[],
    );
}

#[test]
fn static_and_instance_methods_cannot_override_each_other() {
    for (source, expected) in [
        (
            "class A { static void m() {} } class B extends A { void m() {} }",
            InstanceMethodOverridesStatic,
        ),
        (
            "class A { void m() {} } class B extends A { static void m() {} }",
            StaticMethodHidesInstance,
        ),
    ] {
        let found = run(OverrideRulesCheck, source);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].kind, expected);
        assert_eq!(selected_text(source, &found[0]), "m");
        let related = &found[0].context.as_ref().unwrap().related;
        assert_eq!(related.len(), 1);
    }
    expect(
        OverrideRulesCheck,
        "class A { static void m() {} } class B extends A { static void m() {} }",
        &[],
    );
    expect(
        OverrideRulesCheck,
        "class A { void m() {} } class B extends A { void m(int i) {} }",
        &[],
    );
}

#[test]
fn overrides_compare_returns_and_visibility() {
    expect(
        OverrideRulesCheck,
        "class A { int m() { return 0; } } class B extends A { boolean m() { return true; } }",
        &[OverrideIncompatibleReturn],
    );
    expect(
        OverrideRulesCheck,
        "class A { A m() { return this; } } class B extends A { B m() { return this; } }",
        &[],
    );
    expect(
        OverrideRulesCheck,
        "class A { public void m() {} } class B extends A { protected void m() {} }",
        &[OverrideWeakerAccess],
    );
    expect(
        OverrideRulesCheck,
        "class A { protected void m() {} } class B extends A { public void m() {} }",
        &[],
    );
    expect(
        OverrideRulesCheck,
        "class A { final void m() {} } class B extends A { void m() {} }",
        &[OverridesFinalStaticOrPrivate],
    );
    expect(
        OverrideRulesCheck,
        "class A { private void m() {} } class B extends A { void m() {} }",
        &[],
    );
}

#[test]
fn variable_arity_is_checked_even_when_erased_types_match() {
    expect(
        OverrideRulesCheck,
        "class A { void m(int... a) {} } class B extends A { void m(int[] a) {} }",
        &[OverrideDropsVarargs],
    );
    expect(
        OverrideRulesCheck,
        "class A { void m(int[] a) {} } class B extends A { void m(int... a) {} }",
        &[OverrideAddsVarargs],
    );
    expect(
        OverrideRulesCheck,
        "class A { void m(int... a) {} } class B extends A { void m(int... a) {} }",
        &[],
    );
}

#[test]
fn raw_override_returns_warn_but_covariant_generic_returns_do_not() {
    expect(
        OverrideRulesCheck,
        "class Box<T> {} class A { Box<A> m() { return null; } } class B extends A { Box m() { return null; } }",
        &[UncheckedOverrideReturn],
    );
    expect(
        OverrideRulesCheck,
        "class Box<T> {} class A { Box<A> m() { return null; } } class B extends A { Box<A> m() { return null; } }",
        &[],
    );
}

#[test]
fn concrete_classes_implement_abstract_members_after_substitution() {
    let source = "interface I<T> { void m(T t); } class A {} class C implements I<A> {}";
    let found = run(AbstractMethodNotImplementedCheck, source);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, AbstractMethodNotImplemented);
    assert_eq!(found[0].args[0], "C");
    assert_eq!(found[0].args[1], "m");
    assert_eq!(found[0].args[2], "I");
    expect(
        AbstractMethodNotImplementedCheck,
        "interface I<T> { void m(T t); } class A {} class C implements I<A> { public void m(A t) {} }",
        &[],
    );
    expect(
        AbstractMethodNotImplementedCheck,
        "interface I { void m(); } abstract class C implements I {}",
        &[],
    );
    expect(
        AbstractMethodNotImplementedCheck,
        "class C implements Missing {}",
        &[],
    );
    expect(
        AbstractMethodNotImplementedCheck,
        "interface I { void m(); void n(); } class C implements I {}",
        &[AbstractMethodNotImplemented],
    );
}

#[test]
fn anonymous_classes_are_checked_for_abstract_members() {
    expect(
        AbstractMethodNotImplementedCheck,
        "interface I { void m(); } class A { I value = new I() {}; }",
        &[AbstractMethodNotImplemented],
    );
    expect(
        AbstractMethodNotImplementedCheck,
        "interface I { void m(); } class A { I value = new I() { public void m() {} }; }",
        &[],
    );
}

#[test]
fn override_related_location_belongs_to_the_declaring_file_and_changes_with_edits() {
    let mut db = crate::database();
    let parent_source = "package p; class Parent { public final void run() {} }";
    let (parent, parent_id) = db.add_java(parent_source);
    let child_source = "package p; class Child extends Parent { public void run() {} }";
    let (child, _) = db.add_java(child_source);
    let found = crate::check_file(&mut db, child, OverrideRulesCheck, &[]);
    crate::assert_kinds(&found, &[OverridesFinalStaticOrPrivate], child_source);
    assert_eq!(selected_text(child_source, &found[0]), "run");
    let related = &found[0].context.as_ref().unwrap().related;
    assert_eq!(related.len(), 1);
    assert_eq!(related[0].file, parent_id);
    assert_eq!(
        &parent_source[usize::from(related[0].range.start())..usize::from(related[0].range.end())],
        "run"
    );
    db.set_file_text(parent, "package p; class Parent { public void run() {} }");
    assert!(crate::check_file(&mut db, child, OverrideRulesCheck, &[]).is_empty());
}

#[test]
fn package_private_methods_cannot_be_overridden_from_another_package() {
    let mut db = crate::database();
    db.add_java(
        "package p; public class Parent { final void run() {} public final void stop() {} }",
    );
    let source = "package q; class Child extends p.Parent { void run() {} public void stop() {} }";
    let (child, _) = db.add_java(source);
    let found = crate::check_file(&mut db, child, OverrideRulesCheck, &[]);
    crate::assert_kinds(&found, &[OverridesFinalStaticOrPrivate], source);
    assert_eq!(found[0].args[0], "stop");
    assert_eq!(selected_text(source, &found[0]), "stop");
}

#[test]
fn inherited_unchecked_return_warns_at_each_implementation_class() {
    let source = "class Box<T> {} interface I { Box<I> get(); } class Parent { public Box get() { return null; } } class Child extends Parent implements I {} class Grandchild extends Child {}";
    let found = run(OverrideRulesCheck, source);
    crate::assert_kinds(
        &found,
        &[UncheckedOverrideReturn, UncheckedOverrideReturn],
        source,
    );
    assert_eq!(selected_text(source, &found[0]), "class");
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("class Child").unwrap()
    );
    assert_eq!(selected_text(source, &found[1]), "class");
    assert_eq!(
        usize::from(found[1].range.start()),
        source.find("class Grandchild").unwrap()
    );
}

#[test]
fn warning_gate_does_not_disable_override_errors() {
    let mut db = crate::database();
    let source = "class Parent { final void m(int... values) {} } class Child extends Parent { void m(int[] values) {} }";
    let (file, _) = db.add_java(source);
    let off = crate::check_file(&mut db, file, OverrideRulesCheck, &[]);
    crate::assert_kinds(&off, &[OverridesFinalStaticOrPrivate], source);
    let on = crate::check_file(&mut db, file, OverrideRulesCheck, &[OverrideDropsVarargs]);
    crate::assert_kinds(
        &on,
        &[OverrideDropsVarargs, OverridesFinalStaticOrPrivate],
        source,
    );
}

#[test]
fn local_classes_and_enum_constant_bodies_are_checked_for_abstract_members() {
    expect(
        AbstractMethodNotImplementedCheck,
        "interface Action { void run(); } class Container { void m() { class Local implements Action {} } }",
        &[AbstractMethodNotImplemented],
    );
    expect(
        AbstractMethodNotImplementedCheck,
        "interface Action { void run(); } class Container { void m() { class Local implements Action { public void run() {} } } }",
        &[],
    );
    let source = "enum E { ONE { void run() {} }, TWO {}; abstract void run(); }";
    let found = run(AbstractMethodNotImplementedCheck, source);
    crate::assert_kinds(&found, &[AbstractMethodNotImplemented], source);
    assert_eq!(selected_text(source, &found[0]).trim(), "TWO");
}

#[test]
fn inherited_abstract_method_disappears_when_its_supertype_is_edited() {
    let mut db = crate::database();
    let (interface, _) = db.add_java("package p; interface Action { void run(); }");
    let source = "package p; class Concrete implements Action {}";
    let (concrete, _) = db.add_java(source);
    let found = crate::check_file(&mut db, concrete, AbstractMethodNotImplementedCheck, &[]);
    crate::assert_kinds(&found, &[AbstractMethodNotImplemented], source);
    db.set_file_text(
        interface,
        "package p; interface Action { default void run() {} }",
    );
    assert!(
        crate::check_file(&mut db, concrete, AbstractMethodNotImplementedCheck, &[]).is_empty()
    );
}

#[test]
fn binary_methods_supply_final_static_return_and_varargs_override_rules() {
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive,
    };

    let parent = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Parent",
        methods: &[
            ClassMemberSpec {
                name: "run",
                descriptor: "()V",
                access_flags: 0x0111,
                ..Default::default()
            },
            ClassMemberSpec {
                name: "ping",
                descriptor: "()V",
                access_flags: 0x0109,
                ..Default::default()
            },
            ClassMemberSpec {
                name: "value",
                descriptor: "()I",
                access_flags: 0x0101,
                ..Default::default()
            },
            ClassMemberSpec {
                name: "items",
                descriptor: "([I)V",
                access_flags: 0x0181,
                ..Default::default()
            },
        ],
        ..Default::default()
    });
    let mut db = crate::database();
    install_class_archive(&mut db, "methods", &[("p/Parent.class", &parent)]);
    for (body, expected) in [
        ("public void run() {}", OverridesFinalStaticOrPrivate),
        ("public void ping() {}", InstanceMethodOverridesStatic),
        (
            "public boolean value() { return false; }",
            OverrideIncompatibleReturn,
        ),
        ("public void items(int[] items) {}", OverrideDropsVarargs),
    ] {
        let source = format!("class Child extends p.Parent {{ {body} }}");
        let (file, _) = db.add_java(&source);
        let found = crate::check_file(&mut db, file, OverrideRulesCheck, &[OverrideDropsVarargs]);
        crate::assert_kinds(&found, &[expected], &source);
        assert!(
            found[0].related().is_empty(),
            "a binary method has no source range to connect"
        );
        db.set_file_text(file, "class Other {} ");
    }
}

#[test]
fn generic_binary_abstract_method_signature_is_substituted_at_the_source_boundary() {
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive,
    };

    let action = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Action",
        access_flags: 0x0601,
        signature: Some("<T:Ljava/lang/Object;>Ljava/lang/Object;"),
        methods: &[ClassMemberSpec {
            name: "apply",
            descriptor: "(Ljava/lang/Object;)V",
            access_flags: 0x0401,
            signature: Some("(TT;)V"),
            ..Default::default()
        }],
        ..Default::default()
    });
    let mut db = crate::database();
    install_class_archive(&mut db, "generic-abstract", &[("p/Action.class", &action)]);
    let source = "class Child implements p.Action<Child> {}";
    let (file, _) = db.add_java(source);
    let found = crate::check_file(&mut db, file, AbstractMethodNotImplementedCheck, &[]);
    crate::assert_kinds(&found, &[AbstractMethodNotImplemented], source);
    assert_eq!(found[0].args[0], "Child");
    assert_eq!(found[0].args[1], "apply");
    assert_eq!(found[0].args[2], "Action");
    db.set_file_text(
        file,
        "class Child implements p.Action<Child> { public void apply(Child input) {} }",
    );
    assert!(crate::check_file(&mut db, file, AbstractMethodNotImplementedCheck, &[]).is_empty());
}

#[test]
fn completing_a_missing_superinterface_activates_and_then_satisfies_an_abstract_obligation() {
    let mut db = crate::database();
    let (parent, _) = db.add_java("interface Parent extends Missing {}");
    let source = "class Child implements Parent {}";
    let (file, _) = db.add_java(source);
    assert!(crate::check_file(&mut db, file, AbstractMethodNotImplementedCheck, &[]).is_empty());
    let (missing, _) = db.add_java("interface Missing { void required(); }");
    let found = crate::check_file(&mut db, file, AbstractMethodNotImplementedCheck, &[]);
    crate::assert_kinds(&found, &[AbstractMethodNotImplemented], source);
    assert_eq!(found[0].args[1], "required");
    assert_eq!(found[0].args[2], "Missing");
    db.set_file_text(missing, "interface Missing { default void required() {} }");
    assert!(crate::check_file(&mut db, file, AbstractMethodNotImplementedCheck, &[]).is_empty());
    db.set_file_text(parent, "interface Parent { void other(); }");
    let found = crate::check_file(&mut db, file, AbstractMethodNotImplementedCheck, &[]);
    crate::assert_kinds(&found, &[AbstractMethodNotImplemented], source);
    assert_eq!(found[0].args[1], "other");
}

#[test]
fn generic_inheritance_substitutes_across_multiple_interfaces() {
    let source = "class A {} class B {} interface Base<T> { void accept(T value); } interface Mid<U> extends Base<U> {} interface Leaf<V> extends Mid<V> {} class C implements Leaf<A> { public void accept(B value) {} }";
    let found = run(AbstractMethodNotImplementedCheck, source);
    crate::assert_kinds(&found, &[AbstractMethodNotImplemented], source);
    assert_eq!(found[0].args[1], "accept");
    assert_eq!(found[0].args[2], "Base");
    let corrected = source.replace("accept(B value)", "accept(A value)");
    expect(AbstractMethodNotImplementedCheck, &corrected, &[]);
}

#[test]
fn inherited_abstract_method_can_be_satisfied_by_a_more_specific_default() {
    let source = "interface A { void run(); } interface B extends A { default void run() {} } class C implements B {} interface D extends B { void run(); } class E implements D {}";
    let found = run(AbstractMethodNotImplementedCheck, source);
    crate::assert_kinds(&found, &[AbstractMethodNotImplemented], source);
    assert_eq!(found[0].args[0], "E");
    assert_eq!(found[0].args[1], "run");
    assert_eq!(found[0].args[2], "D");
}

#[test]
fn override_visibility_uses_the_most_restrictive_allowed_access_for_each_base() {
    for (base, child, expected) in [
        ("protected", "public", false),
        ("protected", "protected", false),
        ("protected", "", true),
        ("public", "protected", true),
        ("", "private", true),
        ("private", "private", false),
    ] {
        let source = format!(
            "class A {{ {base} void m() {{}} }} class B extends A {{ {child} void m() {{}} }}"
        );
        let found = run(OverrideRulesCheck, &source);
        crate::assert_kinds(
            &found,
            if expected {
                &[OverrideWeakerAccess]
            } else {
                &[]
            },
            &source,
        );
        if expected {
            assert_eq!(selected_text(&source, &found[0]), "m");
        }
    }
}

#[test]
fn concrete_local_classes_implement_instantiated_abstract_methods() {
    let source = "abstract class Base<T> { abstract T get(T value); } class C { void f() { class Good extends Base<C> { C get(C value) { return value; } } class Bad extends Base<C> { Object get(Object value) { return value; } } } }";
    let found = run(AbstractMethodNotImplementedCheck, source);
    crate::assert_kinds(&found, &[AbstractMethodNotImplemented], source);
    assert_eq!(found[0].args[0], "Bad");
    assert_eq!(found[0].args[1], "get");
    assert_eq!(found[0].args[2], "Base");
}

#[test]
fn override_annotations_are_checked_in_local_and_anonymous_method_bodies() {
    let source = "class Base { void f() {} } class C { void m() { class Local extends Base { @Override void absent() {} @Override void f() {} } Object a = new Base() { @Override void missing() {} @Override void f() {} }; record R(int x) { @Override public int x() {return x;} @Override public void extra() {} } } enum E { ONE { @Override void wrong() {} }; } }";
    let found = run(NotAnOverrideCheck, source);
    crate::assert_kinds(&found, &[NotAnOverride; 4], source);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["absent", "missing", "extra", "wrong"]
    );
    assert!(
        found
            .iter()
            .all(|d| selected_text(source, d).trim() == "@Override")
    );
}

#[test]
fn override_annotations_use_the_selected_local_signature_and_return_type() {
    let source = "class C { void m() { class Base { int f(int n) {return 1;} } class Local extends Base { @Override long f(int n) {return n;} @Override int f(long n) {return (int)n;} } } }";
    let found = run(NotAnOverrideCheck, source);
    crate::assert_kinds(&found, &[NotAnOverride, NotAnOverride], source);
    assert!(found.iter().all(|d| d.args[0] == "f"));
}

#[test]
fn local_override_annotations_recompute_after_a_supertype_method_edit() {
    let mut db = crate::database();
    let (parent, _) = db.add_java("class Base { void first() {} }");
    let source = "class C { void m() { class Local extends Base { @Override void second() {} } } }";
    let (file, _) = db.add_java(source);
    let found = crate::check_file(&mut db, file, NotAnOverrideCheck, &[]);
    crate::assert_kinds(&found, &[NotAnOverride], source);
    db.set_file_text(parent, "class Base { void second() {} }");
    assert!(crate::check_file(&mut db, file, NotAnOverrideCheck, &[]).is_empty());
}

#[test]
fn overriding_rules_check_all_member_signatures_in_local_and_anonymous_classes() {
    let source = "class Base { final void f() {} int r() {return 0;} public void v(){} static void s(){} void t(){} void w(int... n){} } class C { void m() { class Local extends Base { void f(){} long r(){return 0;} void v(){} void s(){} static void t(){} void w(int[] n){} } Object o = new Base(){ void f(){} long r(){return 0;} void v(){} void s(){} static void t(){} void w(int[] n){} }; } }";
    let mut found = run(OverrideRulesCheck, source).to_vec();
    found.sort_by_key(|d| d.range.start());
    let expected = [
        OverridesFinalStaticOrPrivate,
        OverrideIncompatibleReturn,
        OverrideWeakerAccess,
        InstanceMethodOverridesStatic,
        StaticMethodHidesInstance,
        OverrideDropsVarargs,
    ];
    crate::assert_kinds(&found, &expected.repeat(2), source);
    assert_eq!(
        found
            .iter()
            .map(|d| selected_text(source, d))
            .collect::<Vec<_>>(),
        ["f", "r", "v", "s", "t", "w"].repeat(2)
    );
    for diagnostic in found.iter() {
        let related = &diagnostic.context.as_ref().unwrap().related;
        assert_eq!(related.len(), 1);
        assert_eq!(related[0].range.len(), diagnostic.range.len());
    }
}

#[test]
fn override_related_location_uses_the_local_superclass_method_index() {
    let source = "class C { void m() { class Base { int field; final void f(int n){} void f(long n){} } class Child extends Base { void f(int n){} void f(long n){} } } }";
    let found = run(OverrideRulesCheck, source);
    crate::assert_kinds(&found, &[OverridesFinalStaticOrPrivate], source);
    assert_eq!(selected_text(source, &found[0]), "f");
    let related = &found[0].context.as_ref().unwrap().related;
    assert_eq!(related.len(), 1);
    assert_eq!(
        usize::from(related[0].range.start()),
        source.find("f(int n)").unwrap()
    );
    assert_eq!(
        usize::from(found[0].range.start()),
        source.rfind("f(int n)").unwrap()
    );
}

#[test]
fn valid_local_and_anonymous_overloads_do_not_trigger_override_rules() {
    let source = "class Base { private void f(){} public int r(int n){return n;} void w(int... n){} static void s(){} } class C { void m() { class Local extends Base { void f(){} public int r(long n){return 0;} void w(int... n){} static void s(){} } Object o = new Base(){ void f(){} public int r(int n){return n;} void w(int... n){} static void s(){} }; } }";
    expect(OverrideRulesCheck, source, &[]);
}

#[test]
fn override_rules_revalidate_when_a_binary_super_method_changes_finality() {
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive,
    };
    let library = |flags| {
        class_file_bytes(&ClassFileSpec {
            internal_name: "p/Base",
            methods: &[ClassMemberSpec {
                name: "f",
                descriptor: "()V",
                access_flags: flags,
                ..Default::default()
            }],
            ..Default::default()
        })
    };
    let mut db = crate::database();
    let final_base = library(0x0011);
    install_class_archive(&mut db, "override-lib", &[("p/Base.class", &final_base)]);
    let source = "class C { void m() { class Local extends p.Base { public void f(){} } Object o=new p.Base(){public void f(){} }; } }";
    let (file, _) = db.add_java(source);
    let found = crate::check_file(&mut db, file, OverrideRulesCheck, &[]);
    crate::assert_kinds(&found, &[OverridesFinalStaticOrPrivate; 2], source);
    let open_base = library(0x0001);
    install_class_archive(&mut db, "override-lib", &[("p/Base.class", &open_base)]);
    assert!(crate::check_file(&mut db, file, OverrideRulesCheck, &[]).is_empty());
}

#[test]
fn abstract_method_obligations_revalidate_after_binary_interface_method_changes_defaultness() {
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive,
    };
    let mut db = crate::database();
    let source = "class C implements p.Task {}";
    let (file, _) = db.add_java(source);
    for (access_flags, expected) in [
        (0x0401, &[AbstractMethodNotImplemented][..]),
        (0x0001, &[][..]),
        (0x0401, &[AbstractMethodNotImplemented][..]),
    ] {
        let bytes = class_file_bytes(&ClassFileSpec {
            internal_name: "p/Task",
            access_flags: 0x0601,
            methods: &[ClassMemberSpec {
                name: "run",
                descriptor: "()V",
                access_flags,
                ..Default::default()
            }],
            ..Default::default()
        });
        install_class_archive(&mut db, "obligation-edit", &[("p/Task.class", &bytes)]);
        crate::assert_kinds(
            &crate::check_file(&mut db, file, AbstractMethodNotImplementedCheck, &[]),
            expected,
            source,
        );
    }
}

#[test]
fn override_rules_revalidate_after_binary_method_staticness_changes() {
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive,
    };
    let mut db = crate::database();
    let source = "class Child extends p.Base { public void f() {} }";
    let (file, _) = db.add_java(source);
    for (access_flags, expected) in [
        (0x0001, &[][..]),
        (0x0009, &[InstanceMethodOverridesStatic][..]),
        (0x0011, &[OverridesFinalStaticOrPrivate][..]),
        (0x0001, &[][..]),
    ] {
        let bytes = class_file_bytes(&ClassFileSpec {
            internal_name: "p/Base",
            methods: &[ClassMemberSpec {
                name: "f",
                descriptor: "()V",
                access_flags,
                ..Default::default()
            }],
            ..Default::default()
        });
        install_class_archive(&mut db, "override-flags-edit", &[("p/Base.class", &bytes)]);
        let found = crate::check_file(&mut db, file, OverrideRulesCheck, &[]);
        crate::assert_kinds(&found, expected, source);
        assert!(found.iter().all(|d| d.related().is_empty()));
    }
}

#[test]
fn interface_override_annotations_accept_public_object_methods_and_reject_protected_ones() {
    use vlie_salsa::Language;
    use vlie_test_mocks::TestDb;

    let mut db = TestDb::new();
    db.add_file_at(
        "java/lang/Object.java",
        "package java.lang; public class Object { public String toString() { return null; } public int hashCode() { return 0; } public boolean equals(Object o) { return false; } protected Object clone() { return this; } protected void finalize() {} }",
        Language::Java,
    );
    db.add_file_at(
        "java/lang/String.java",
        "package java.lang; public final class String {}",
        Language::Java,
    );
    db.add_file_at(
        "java/lang/Override.java",
        "package java.lang; public @interface Override {}",
        Language::Java,
    );
    let source = "interface Api { @Override String toString(); @Override int hashCode(); @Override boolean equals(Object o); @Override Object clone(); @Override void finalize(); } class Concrete { @Override protected Object clone() { return this; } @Override protected void finalize() {} }";
    let (file, _) = db.add_java(source);
    let found = crate::check_file(&mut db, file, NotAnOverrideCheck, &[]);
    crate::assert_kinds(&found, &[NotAnOverride, NotAnOverride], source);
    assert_eq!(found[0].args[0], "clone");
    assert_eq!(found[1].args[0], "finalize");

    let mut no_object_db = TestDb::new();
    let no_object_source = "interface Base { void api(); } class Impl implements Base { @Override public int hashCode() { return 0; } @Override public void api() {} @Override public void extra() {} }";
    let (file, _) = no_object_db.add_java(no_object_source);
    let found = crate::check_file(&mut no_object_db, file, NotAnOverrideCheck, &[]);
    crate::assert_kinds(&found, &[NotAnOverride], no_object_source);
    assert_eq!(found[0].args[0], "extra");
}

#[test]
fn record_invalid_static_component_accessor_skips_static_override_annotation_error() {
    let source = "record R(int x) { @Override static public int x() { return 0; } @Override static public void other() {} @Override static public int x(int y) { return y; } }";
    let found = run(NotAnOverrideCheck, source);
    crate::assert_kinds(
        &found,
        &[StaticMethodAnnotatedOverride, StaticMethodAnnotatedOverride],
        source,
    );
    assert_eq!(found[0].args[0], "other");
    assert_eq!(found[1].args[0], "x");
    assert!(usize::from(found[1].range.start()) > source.find("other()").unwrap());
}

#[test]
fn generic_subsignature_override_annotations_distinguish_raw_erasure_from_mismatch() {
    expect(
        NotAnOverrideCheck,
        "class Box<T> {} class Base { void take(Box<Base> b) {} } class RawChild extends Base { @Override void take(Box b) {} }",
        &[],
    );
    expect(
        NotAnOverrideCheck,
        "class Box<T> {} class Other {} class Base { void take(Box<Base> b) {} } class BadChild extends Base { @Override void take(Box<Other> b) {} }",
        &[NotAnOverride],
    );
    expect(
        NotAnOverrideCheck,
        "class Base { int count() { return 0; } } class Child extends Base { @Override boolean count() { return false; } }",
        &[NotAnOverride],
    );
    let mut db = crate::database();
    db.add_java("package p; public class Parent { void hidden() {} }");
    let source = "package q; class Child extends p.Parent { @Override void hidden() {} }";
    let (child, _) = db.add_java(source);
    let found = crate::check_file(&mut db, child, NotAnOverrideCheck, &[]);
    crate::assert_kinds(&found, &[NotAnOverride], source);
    assert_eq!(found[0].args[0], "hidden");
}

#[test]
fn return_substitutability_checks_primitives_void_arrays_generics_and_suppression() {
    expect(
        OverrideRulesCheck,
        "class A { int m() { return 0; } } class B extends A { long m() { return 0; } }",
        &[OverrideIncompatibleReturn],
    );
    expect(
        OverrideRulesCheck,
        "class A { void m() {} } class B extends A { int m() { return 0; } }",
        &[OverrideIncompatibleReturn],
    );
    expect(
        OverrideRulesCheck,
        "class A { A[] m() { return null; } } class B extends A { B[] m() { return null; } }",
        &[],
    );
    expect(
        OverrideRulesCheck,
        "class A { int[] m() { return null; } } class B extends A { long[] m() { return null; } }",
        &[OverrideIncompatibleReturn],
    );
    expect(
        OverrideRulesCheck,
        "class Gen<T> { T get() { return null; } } class Sub extends Gen<Sub> { Sub get() { return this; } }",
        &[],
    );
    expect(
        OverrideRulesCheck,
        "class Gen<T> { T get() { return null; } } class Bad extends Gen<Bad> { Gen<Bad> get() { return null; } }",
        &[OverrideIncompatibleReturn],
    );
    expect(
        OverrideRulesCheck,
        "interface A { int m(); } interface B { int m(); } class C implements A, B { public boolean m() { return false; } }",
        &[OverrideIncompatibleReturn],
    );

    let unchecked_source = "class Box<T> {} interface Api { Box<Api> fromInterface(); } class ConcreteBase { Box<ConcreteBase> fromConcrete() { return null; } } class Child extends ConcreteBase implements Api { public Box fromInterface() { return null; } public Box fromConcrete() { return null; } }";
    let mut db = crate::database();
    let (file, _) = db.add_java(unchecked_source);
    assert!(crate::check_file(&mut db, file, OverrideRulesCheck, &[]).is_empty());
    let mut found = crate::check_file(
        &mut db,
        file,
        OverrideRulesCheck,
        &[UncheckedOverrideReturn],
    )
    .to_vec();
    found.sort_by_key(|d| d.range.start());
    crate::assert_kinds(
        &found,
        &[UncheckedOverrideReturn, UncheckedOverrideReturn],
        unchecked_source,
    );
    assert_eq!(
        found[0]
            .context
            .as_ref()
            .and_then(|c| c.suppression_at)
            .map(usize::from),
        unchecked_source.find(" class Child"),
    );
    assert!(
        found[1]
            .context
            .as_ref()
            .and_then(|c| c.suppression_at)
            .is_none()
    );
}

#[test]
fn interface_implementations_and_varargs_addition_gate_enforce_override_rules() {
    let source = "interface I { void pkg(); void prot(); } abstract class C implements I { void pkg() {} protected void prot() {} }";
    let mut found = run(OverrideRulesCheck, source).to_vec();
    found.sort_by_key(|d| d.range.start());
    crate::assert_kinds(
        &found,
        &[OverrideWeakerAccess, OverrideWeakerAccess],
        source,
    );
    assert_eq!(&*found[0].args, ["package-private", "public"]);
    assert_eq!(&*found[1].args, ["protected", "public"]);

    let varargs_source =
        "class A { void m(int[] xs) {} } class B extends A { void m(int... xs) {} }";
    let mut db = crate::database();
    let (file, _) = db.add_java(varargs_source);
    assert!(crate::check_file(&mut db, file, OverrideRulesCheck, &[]).is_empty());
    crate::assert_kinds(
        &crate::check_file(&mut db, file, OverrideRulesCheck, &[OverrideAddsVarargs]),
        &[OverrideAddsVarargs],
        varargs_source,
    );
}

#[test]
fn enum_constants_implementing_all_abstract_methods_and_records_are_checked() {
    let unimplemented_enum = "enum Broken { ONE, TWO; abstract void run(); }";
    let found = run(AbstractMethodNotImplementedCheck, unimplemented_enum);
    crate::assert_kinds(&found, &[AbstractMethodNotImplemented], unimplemented_enum);
    assert_eq!(&*found[0].args, ["Broken", "run", "Broken"]);

    expect(
        AbstractMethodNotImplementedCheck,
        "enum Complete { ONE { void run() {} }, TWO { void run() {} }; abstract void run(); }",
        &[],
    );

    let records = "interface HasId { int id(); } record GoodRecord(int id) implements HasId {} record BadRecord(int other) implements HasId {}";
    let found = run(AbstractMethodNotImplementedCheck, records);
    crate::assert_kinds(&found, &[AbstractMethodNotImplemented], records);
    assert_eq!(&*found[0].args, ["BadRecord", "id", "HasId"]);

    let conflicting_args = "interface I<T> { void accept(T t); } class A {} class B {} class Clash implements I<A>, I<B> {}";
    expect(AbstractMethodNotImplementedCheck, conflicting_args, &[]);
    expect(
        InheritsGenericWithDifferentArgsCheck,
        conflicting_args,
        &[InheritsGenericWithDifferentArgs],
    );
}

#[test]
fn package_private_abstract_methods_only_obligate_same_package_subclasses() {
    let mut db = crate::database();
    db.add_java("package p; public abstract class Base { abstract void secret(); }");
    let same_pkg_source = "package p; class SamePkg extends Base {}";
    let (same_pkg, _) = db.add_java(same_pkg_source);
    let found = crate::check_file(&mut db, same_pkg, AbstractMethodNotImplementedCheck, &[]);
    crate::assert_kinds(&found, &[AbstractMethodNotImplemented], same_pkg_source);
    assert_eq!(&*found[0].args, ["SamePkg", "secret", "Base"]);

    let cross_pkg_source = "package q; class CrossPkg extends p.Base {}";
    let (cross_pkg, _) = db.add_java(cross_pkg_source);
    assert!(
        crate::check_file(&mut db, cross_pkg, AbstractMethodNotImplementedCheck, &[]).is_empty()
    );
}
