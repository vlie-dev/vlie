// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::support::{assert_kinds, cases, run, set_release};
use vlie_analysis_declarations_java::construction::*;
use vlie_analysis_semantic_context::semantic::SemanticContext;
use vlie_core::JavaVersion;
use vlie_diagnostics::DiagnosticKind as K;
use vlie_syntax_kind::SyntaxKind as S;
use vlie_test_mocks::TestDb;

#[test]
fn constructor_invocation_belongs_to_the_immediate_body_and_occurs_once() {
    cases(
        ConstructorInvocationPlacementCheck,
        &[
            ("class A { A() { super(); } }", &[]),
            (
                "class A { void f() { super(); } }",
                &[K::ConstructorCallOutsideConstructor],
            ),
            (
                "class A { A() { if (true) super(); } }",
                &[K::ConstructorCallNotAllowedHere],
            ),
            (
                "class A { A() { super(); super(); } }",
                &[K::RedundantConstructorInvocation],
            ),
        ],
    );
}

#[test]
fn early_construction_context_excludes_statements_after_invocation() {
    let (mut db, file) =
        TestDb::single_java("class A { A() { int x = 1; super(x); int y = 2; } A(int x) {} }");
    db.seal_workspace();
    let cx = SemanticContext::new(db.db(), file);
    let root = cx.cst_root();
    let decl = root
        .children()
        .find(|node| node.kind() == S::CLASS_DECL)
        .unwrap();
    let body = class_body(&decl).unwrap();
    let ctors: Vec<_> = body
        .children()
        .filter(|node| node.kind() == S::CONSTRUCTOR_DECL)
        .collect();
    let (statements, early) = early_construction_context(&ctor_body(&ctors[0]).unwrap()).unwrap();
    assert_eq!(statements.len(), 1);
    assert!(statements[0].text().to_string().contains("x = 1"));
    assert_eq!(early.len(), 2);
    assert_eq!(early.last().unwrap().kind(), S::ARG_LIST);
    assert!(early.last().unwrap().text().to_string().contains('x'));
    assert!(early_construction_context(&ctor_body(&ctors[1]).unwrap()).is_none());
    assert!(class_body(&ctors[0]).is_none());
    assert!(ctor_body(&decl).is_none());
}

#[test]
fn this_reference_before_explicit_constructor_invocation() {
    cases(
        ReferenceBeforeCtorCheck,
        &[
            (
                "class A { A() { int x = this.hashCode(); super(); } }",
                &[K::ReferenceBeforeConstructorCalled],
            ),
            ("class A { int x; A() { this.x = 1; super(); } }", &[]),
            (
                "class A { A() { return; super(); } }",
                &[K::ReturnBeforeConstructorInvocation],
            ),
            ("class A { A() { super(); this.hashCode(); } }", &[]),
            ("class A { A() { this.hashCode(); } }", &[]),
        ],
    );
}

#[test]
fn enum_constructors_cannot_call_super_explicitly() {
    cases(
        SuperInEnumCtorCheck,
        &[
            (
                "enum E { A; E() { super(); } }",
                &[K::SuperCallInEnumConstructor],
            ),
            ("enum E { A; E() { this(1); } E(int i) {} }", &[]),
            ("class E { E() { super(); } }", &[]),
        ],
    );
}

#[test]
fn only_object_itself_has_no_super_constructor() {
    for (source, expected) in [
        (
            "package java.lang; class Object { Object() { super(); } }",
            &[K::SuperCallInObject][..],
        ),
        ("class Object { Object() { super(); } }", &[][..]),
        ("package java.lang; class Object { Object() {} }", &[][..]),
    ] {
        let (mut db, file) = TestDb::single_java(source);
        db.seal_workspace();
        set_release(&mut db, JavaVersion(8));
        assert_kinds(&run(&db, file, SuperCallInObjectCheck), expected, source);
        set_release(&mut db, JavaVersion(17));
        assert!(run(&db, file, SuperCallInObjectCheck).is_empty());
    }
}

#[test]
fn prologue_returns_and_instance_uses_respect_lambda_and_nested_class_boundaries() {
    cases(
        ReferenceBeforeCtorCheck,
        &[
            (
                "class A { A() { Runnable r = () -> { return; }; super(); } }",
                &[],
            ),
            (
                "class A { A() { Runnable r = () -> this.hashCode(); super(); } }",
                &[K::ReferenceBeforeConstructorCalled],
            ),
            (
                "class A { A() { class Local { void f() { this.hashCode(); return; } } super(); } }",
                &[],
            ),
            (
                "class A { A() { Object local = new Object() { void f() { this.hashCode(); return; } }; super(); } }",
                &[],
            ),
            (
                "class O { class A { A() { O.this.hashCode(); super(); } } }",
                &[],
            ),
            (
                "class A { A() { A.this.hashCode(); super(); } }",
                &[K::ReferenceBeforeConstructorCalled],
            ),
            (
                "class A { A() { super(this.hashCode()); } }",
                &[K::ReferenceBeforeConstructorCalled],
            ),
        ],
    );
}

#[test]
fn constructor_invocation_placement_distinguishes_lambda_initializer_and_qualified_calls() {
    cases(
        ConstructorInvocationPlacementCheck,
        &[
            (
                "class A { { super(); } }",
                &[K::ConstructorCallOutsideConstructor],
            ),
            (
                "class A { static { this(); } }",
                &[K::ConstructorCallOutsideConstructor],
            ),
            (
                "class A { A() { Runnable r = () -> { super(); }; super(); } }",
                &[K::ConstructorCallOutsideConstructor],
            ),
            (
                "class O { class B {} } class C extends O.B { C(O o) { o.super(); } }",
                &[],
            ),
            (
                "class A { A() { { this(); } super(); } }",
                &[K::ConstructorCallNotAllowedHere],
            ),
            (
                "class A { A() { this(0); super(); } A(int x) {} }",
                &[K::RedundantConstructorInvocation],
            ),
        ],
    );
}

#[test]
fn qualified_superclass_invocation_uses_its_receiver_and_own_arguments() {
    let source = "class Outer { class Parent { <T> Parent(int n) {} } } class C extends Outer.Parent { Outer outer; C() { this.outer.super(0); } C(int n) { makeOuter().super(this.hashCode()); } static Outer makeOuter() {return null;} C(Outer outer) { outer.super(0); } C(byte n) { this.outer.<Object>super(this.hashCode()); } }";
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    let found = run(&db, file, ReferenceBeforeCtorCheck);
    assert_kinds(&found, &[K::ReferenceBeforeConstructorCalled; 4], source);
    assert_eq!(
        found
            .iter()
            .map(|d| crate::support::diagnostic_text(source, d).trim())
            .collect::<Vec<_>>(),
        ["this", "this", "this", "this"]
    );
    let cx = SemanticContext::new(db.db(), file);
    let root = cx.cst_root();
    let ctor = root
        .descendants()
        .find(|node| {
            node.kind() == S::CONSTRUCTOR_DECL
                && node.text().to_string().contains("makeOuter().super")
        })
        .unwrap();
    let (_, early) = early_construction_context(&ctor_body(&ctor).unwrap()).unwrap();
    assert_eq!(
        early.iter().map(|node| node.kind()).collect::<Vec<_>>(),
        [S::CALL_EXPR, S::ARG_LIST]
    );
    assert_eq!(early[0].text().to_string().trim(), "makeOuter()");
    assert!(early[1].text().to_string().contains("this.hashCode()"));
}

#[test]
fn noncanonical_record_constructors_have_an_early_construction_context() {
    cases(
        ReferenceBeforeCtorCheck,
        &[
            (
                "record R(int value) { R() { this(this.value); } }",
                &[K::ReferenceBeforeConstructorCalled],
            ),
            (
                "record R(int value) { R() { return; this(0); } }",
                &[K::ReturnBeforeConstructorInvocation],
            ),
            (
                "record R(int value) { R() { this(0); this.hashCode(); } }",
                &[],
            ),
            (
                "record R(int value) { R { value = Math.abs(value); } }",
                &[],
            ),
        ],
    );
}

#[test]
fn superinterface_qualified_super_in_prologue_is_rejected_while_enclosing_super_is_allowed() {
    cases(
        ReferenceBeforeCtorCheck,
        &[
            (
                "interface Intf { default int f() { return 1; } } class C implements Intf { C() { int x = Intf.super.f(); super(); } }",
                &[K::ReferenceBeforeConstructorCalled],
            ),
            (
                "interface OuterIntf { default int f() { return 1; } class Inner implements OuterIntf { Inner() { int x = OuterIntf.super.f(); super(); } } }",
                &[K::ReferenceBeforeConstructorCalled],
            ),
            (
                "class Host { void m() { interface LocalIntf { default int f() { return 1; } } class Local implements LocalIntf { Local() { int x = LocalIntf.super.f(); super(); } } } }",
                &[K::ReferenceBeforeConstructorCalled],
            ),
            (
                "class Base { int g() { return 2; } } class Outer extends Base { class Nested { Nested() { int y = Outer.super.g(); super(); } } }",
                &[],
            ),
            (
                "class Base { int g() { return 2; } } class Sub extends Base { Sub() { int y = Sub.super.g(); super(); } }",
                &[K::ReferenceBeforeConstructorCalled],
            ),
            (
                "class Outer { static class Nested { Nested() { Outer.this.hashCode(); super(); } } }",
                &[],
            ),
        ],
    );
}

#[test]
fn constructor_invocation_placement_covers_control_flow_fields_and_multiple_calls() {
    cases(
        ConstructorInvocationPlacementCheck,
        &[
            (
                "class A { int x = super(); }",
                &[K::ConstructorCallOutsideConstructor],
            ),
            (
                "class A { A() { try { super(); } finally {} } }",
                &[K::ConstructorCallNotAllowedHere],
            ),
            (
                "class A { A(int n) { switch (n) { default: this(); } } }",
                &[K::ConstructorCallNotAllowedHere],
            ),
            (
                "class A { A() { while (false) super(); } }",
                &[K::ConstructorCallNotAllowedHere],
            ),
            (
                "class A { A() { int x = (this()); } }",
                &[K::ConstructorCallNotAllowedHere],
            ),
            (
                "class A { A() { this(1); super(); this(2); } A(int n) {} }",
                &[
                    K::RedundantConstructorInvocation,
                    K::RedundantConstructorInvocation,
                ],
            ),
        ],
    );
}

#[test]
fn object_super_call_respects_java_base_module_placement_on_modern_releases() {
    use std::collections::BTreeMap;

    let mut db = TestDb::new();
    let (java_base_obj, base_id) = db.add_file_at(
        "/w/base/java/lang/Object.java",
        "package java.lang; public class Object { public Object() { super(); } }",
        vlie_salsa::Language::Java,
    );
    let (other_mod_obj, other_id) = db.add_file_at(
        "/w/other/java/lang/Object.java",
        "package java.lang; public class Object { public Object() { super(); } }",
        vlie_salsa::Language::Java,
    );
    let (nested_obj, nested_id) = db.add_file_at(
        "/w/base/java/lang/Holder.java",
        "package java.lang; class Holder { class Object { Object() { super(); } } }",
        vlie_salsa::Language::Java,
    );
    db.seal_workspace();
    set_release(&mut db, JavaVersion(17));
    let placements = vlie_salsa::ModulePlacements::new(
        db.db_mut(),
        BTreeMap::from([
            (
                base_id,
                vlie_salsa::ModulePlacement::Patch {
                    name: "java.base".into(),
                },
            ),
            (
                other_id,
                vlie_salsa::ModulePlacement::Patch {
                    name: "other.mod".into(),
                },
            ),
            (
                nested_id,
                vlie_salsa::ModulePlacement::Patch {
                    name: "java.base".into(),
                },
            ),
        ]),
    );
    db.db_mut().set_module_placements(placements);

    let found = run(&db, java_base_obj, SuperCallInObjectCheck);
    assert_kinds(&found, &[K::SuperCallInObject], "java.base Object");
    assert!(run(&db, other_mod_obj, SuperCallInObjectCheck).is_empty());
    assert!(run(&db, nested_obj, SuperCallInObjectCheck).is_empty());
}

#[test]
fn prologue_field_assignments_allow_parenthesized_targets_and_reject_compound_assignments() {
    cases(
        ReferenceBeforeCtorCheck,
        &[
            ("class A { int x; A() { (this.x) = 1; super(); } }", &[]),
            (
                "class A { int x; A() { this.x += 1; super(); } }",
                &[K::ReferenceBeforeConstructorCalled],
            ),
            (
                "class Base { int x; } class A extends Base { A() { super.x = 1; super(); } }",
                &[K::ReferenceBeforeConstructorCalled],
            ),
            (
                "enum E { ONE; E() { this.hashCode(); this(1); } E(int n) {} }",
                &[K::ReferenceBeforeConstructorCalled],
            ),
        ],
    );
}
