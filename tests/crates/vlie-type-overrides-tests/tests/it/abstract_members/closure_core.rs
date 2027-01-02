// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Core inherited method closure ordering, visibility, and package-private rules.

use super::*;

// ===========================================================================
// 1. inherited_method_closure & InheritedMethodClosure & hierarchy helpers
// ===========================================================================

#[test]
fn closure_order_methods_and_method_metadata_follow_hierarchy_invariants() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package demo;\n\
         public interface I4 { void fromI4(); }\n\
         public interface I3 { void fromI3(); }\n\
         public interface I2 extends I4 { default void fromI2() {} }\n\
         public interface I1 { void firstI1(); void secondI1(); }\n\
         public class A {\n\
             public void alpha(String... args) {}\n\
             public <T> void beta(T value) {}\n\
         }\n\
         public class B extends A implements I3 {\n\
             protected void mid() {}\n\
         }\n\
         public class C extends B implements I1, I2 {\n\
             void firstC() {}\n\
             public void secondC(int x) {}\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let obj = resolve_type(db, view, "java.lang", "Object");
    let a = resolve_type(db, view, "demo", "A");
    let b = resolve_type(db, view, "demo", "B");
    let c = resolve_type(db, view, "demo", "C");
    let i1 = resolve_type(db, view, "demo", "I1");
    let i2 = resolve_type(db, view, "demo", "I2");
    let i3 = resolve_type(db, view, "demo", "I3");
    let i4 = resolve_type(db, view, "demo", "I4");
    let string_id = resolve_type(db, view, "java.lang", "String");

    let closure = inherited_method_closure(db, view, c);
    assert!(closure.complete);
    assert_eq!(closure.order, vec![c, b, a, obj, i3, i1, i2, i4]);

    // `is_interface` distinguishes interfaces, classes, and types outside the closure.
    assert!(!closure.is_interface(c));
    assert!(!closure.is_interface(b));
    assert!(!closure.is_interface(a));
    assert!(!closure.is_interface(obj));
    assert!(closure.is_interface(i1));
    assert!(closure.is_interface(i2));
    assert!(closure.is_interface(i3));
    assert!(closure.is_interface(i4));
    assert!(!closure.is_interface(string_id));

    // Methods within each owner are listed last-declared first.
    let c_names: Vec<&str> = closure
        .methods
        .iter()
        .filter(|m| m.owner == c)
        .map(|m| m.name.as_str())
        .collect();
    assert_eq!(c_names, vec!["secondC", "firstC"]);

    let i1_names: Vec<&str> = closure
        .methods
        .iter()
        .filter(|m| m.owner == i1)
        .map(|m| m.name.as_str())
        .collect();
    assert_eq!(i1_names, vec!["secondI1", "firstI1"]);

    // Verify metadata fields on individual `InheritedMethod` entries.
    let alpha = closure_method(&closure, a, "alpha").expect("A.alpha");
    assert!(alpha.varargs);
    assert!(!alpha.is_generic);
    assert!(!alpha.is_abstract);
    assert!(!alpha.is_static);
    assert_eq!(alpha.visibility, Visibility::Public);
    assert_eq!(
        alpha.erasures.as_deref(),
        Some(&[String::from("java.lang.String[]")][..])
    );

    let beta = closure_method(&closure, a, "beta").expect("A.beta");
    assert!(!beta.varargs);
    assert!(beta.is_generic);
    assert!(!beta.is_abstract);
    assert_eq!(
        beta.erasures.as_deref(),
        Some(&[String::from("java.lang.Object")][..])
    );

    let mid = closure_method(&closure, b, "mid").expect("B.mid");
    assert_eq!(mid.visibility, Visibility::Protected);

    let first_c = closure_method(&closure, c, "firstC").expect("C.firstC");
    assert_eq!(first_c.visibility, Visibility::PackagePrivate);

    let from_i2 = closure_method(&closure, i2, "fromI2").expect("I2.fromI2");
    assert!(!from_i2.is_abstract);
    assert!(from_i2.modifiers.contains(Modifiers::DEFAULT));
    assert_eq!(from_i2.visibility, Visibility::Public);

    let from_i4 = closure_method(&closure, i4, "fromI4").expect("I4.fromI4");
    assert!(from_i4.is_abstract);
    assert_eq!(from_i4.visibility, Visibility::Public);
}

#[test]
fn closure_overload_order_visits_superclass_first_and_interfaces_in_reverse() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package ord;\n\
         public interface Top {}\n\
         public interface IA extends Top {}\n\
         public interface IB {}\n\
         public interface I1 extends IA, IB {}\n\
         public interface I2 extends Top {}\n\
         public interface I3 {}\n\
         public class Base {}\n\
         public class Sub extends Base implements I1, I2, I3 {}\n\
         public interface SubIface extends I1, I2, I3 {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let obj = resolve_type(db, view, "java.lang", "Object");
    let top = resolve_type(db, view, "ord", "Top");
    let ia = resolve_type(db, view, "ord", "IA");
    let ib = resolve_type(db, view, "ord", "IB");
    let i1 = resolve_type(db, view, "ord", "I1");
    let i2 = resolve_type(db, view, "ord", "I2");
    let i3 = resolve_type(db, view, "ord", "I3");
    let base = resolve_type(db, view, "ord", "Base");
    let sub = resolve_type(db, view, "ord", "Sub");
    let sub_iface = resolve_type(db, view, "ord", "SubIface");

    let sub_closure = inherited_method_closure(db, view, sub);
    assert!(sub_closure.complete);
    assert_eq!(
        sub_closure.order,
        vec![sub, base, obj, i1, ia, top, ib, i2, i3]
    );
    // `overload_order` visits the superclass chain first, then interfaces last-to-first,
    // deduplicating diamond ancestors on first visit (`Top` via `I2` before `I1 -> IA`).
    let sub_overload: Vec<TypeId<'_>> = sub_closure.overload_order().collect();
    assert_eq!(sub_overload, vec![sub, base, obj, i3, i2, top, i1, ib, ia]);

    let iface_closure = inherited_method_closure(db, view, sub_iface);
    assert!(iface_closure.complete);
    assert_eq!(
        iface_closure.order,
        vec![sub_iface, i1, ia, top, obj, ib, i2, i3]
    );
    let iface_overload: Vec<TypeId<'_>> = iface_closure.overload_order().collect();
    assert_eq!(
        iface_overload,
        vec![sub_iface, i3, obj, i2, top, i1, ib, ia]
    );
}

#[test]
fn closure_marks_incomplete_on_missing_supertype_while_retaining_known_branches() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package inc;\n\
         public interface Known { void knownMethod(); }\n\
         public class MissingSuper extends DoesNotExist implements Known {\n\
             public void ownMethod() {}\n\
         }\n\
         public interface PartialIface extends Known, MissingIface {\n\
             void ifaceOwn();\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let obj = resolve_type(db, view, "java.lang", "Object");
    let known = resolve_type(db, view, "inc", "Known");
    let missing_super = resolve_type(db, view, "inc", "MissingSuper");
    let partial_iface = resolve_type(db, view, "inc", "PartialIface");

    let cls = inherited_method_closure(db, view, missing_super);
    assert!(
        !cls.complete,
        "unresolved superclass must mark closure incomplete"
    );
    assert!(cls.order.contains(&missing_super));
    assert!(cls.order.contains(&known));
    assert!(cls.order.contains(&obj));
    assert!(closure_method(&cls, missing_super, "ownMethod").is_some());
    assert!(closure_method(&cls, known, "knownMethod").is_some());

    let iface = inherited_method_closure(db, view, partial_iface);
    assert!(
        !iface.complete,
        "unresolved superinterface must mark closure incomplete"
    );
    assert!(iface.order.contains(&known));
    assert!(iface.order.contains(&obj));
    assert!(closure_method(&iface, partial_iface, "ifaceOwn").is_some());
    assert!(closure_method(&iface, known, "knownMethod").is_some());
}

#[test]
fn closure_interface_sees_only_public_object_methods_while_class_sees_protected_ones() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package objvis;\n\
         public interface I {\n\
             void own();\n\
         }\n\
         public class C {\n\
             void own() {}\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let obj = resolve_type(db, view, "java.lang", "Object");
    let iface = resolve_type(db, view, "objvis", "I");
    let cls = resolve_type(db, view, "objvis", "C");

    let iface_closure = inherited_method_closure(db, view, iface);
    assert!(iface_closure.complete);
    assert!(iface_closure.order.contains(&obj));
    let iface_obj_methods: Vec<&str> = iface_closure
        .methods
        .iter()
        .filter(|m| m.owner == obj)
        .map(|m| m.name.as_str())
        .collect();
    for expected_public in [
        "equals",
        "hashCode",
        "toString",
        "getClass",
        "notify",
        "notifyAll",
        "wait",
    ] {
        assert!(
            iface_obj_methods.contains(&expected_public),
            "interface closure must expose public Object.{expected_public}, got {iface_obj_methods:?}",
        );
    }
    assert!(
        !iface_obj_methods.contains(&"clone"),
        "interface must not inherit protected Object.clone (JLS 9.2)",
    );
    assert!(
        !iface_obj_methods.contains(&"finalize"),
        "interface must not inherit protected Object.finalize (JLS 9.2)",
    );
    assert!(
        !iface_obj_methods.contains(&"registerNatives"),
        "interface must not inherit private Object.registerNatives",
    );

    let cls_closure = inherited_method_closure(db, view, cls);
    assert!(cls_closure.complete);
    let cls_obj_methods: Vec<&str> = cls_closure
        .methods
        .iter()
        .filter(|m| m.owner == obj)
        .map(|m| m.name.as_str())
        .collect();
    assert!(cls_obj_methods.contains(&"clone"));
    assert!(cls_obj_methods.contains(&"finalize"));
    assert!(cls_obj_methods.contains(&"toString"));
    assert!(
        !cls_obj_methods.contains(&"registerNatives"),
        "class must not inherit private Object.registerNatives",
    );
}

#[test]
fn closure_excludes_static_interface_and_private_supertype_methods_but_keeps_own_members() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package filt;\n\
         public interface I {\n\
             static void staticOnI() {}\n\
             private void privateOnI() {}\n\
             private static void privateStaticOnI() {}\n\
             default void defaultOnI() {}\n\
             void abstractOnI();\n\
         }\n\
         public class Base {\n\
             private void privateOnBase() {}\n\
             private static void privateStaticOnBase() {}\n\
             static void staticOnBase() {}\n\
             protected void protectedOnBase() {}\n\
             public void publicOnBase() {}\n\
         }\n\
         public class Sub extends Base implements I {\n\
             private void ownPrivate() {}\n\
             static void ownStatic() {}\n\
             public void abstractOnI() {}\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let iface = resolve_type(db, view, "filt", "I");
    let base = resolve_type(db, view, "filt", "Base");
    let sub = resolve_type(db, view, "filt", "Sub");

    // On `I` itself, every declared member is retained with accurate flags.
    let i_closure = inherited_method_closure(db, view, iface);
    assert!(i_closure.complete);
    let static_on_i = closure_method(&i_closure, iface, "staticOnI").expect("I.staticOnI");
    assert!(static_on_i.is_static);
    assert!(!static_on_i.is_abstract);
    assert_eq!(static_on_i.visibility, Visibility::Public);

    let private_on_i = closure_method(&i_closure, iface, "privateOnI").expect("I.privateOnI");
    assert!(!private_on_i.is_static);
    assert!(!private_on_i.is_abstract);
    assert_eq!(private_on_i.visibility, Visibility::Private);

    let default_on_i = closure_method(&i_closure, iface, "defaultOnI").expect("I.defaultOnI");
    assert!(!default_on_i.is_static);
    assert!(!default_on_i.is_abstract);

    let abstract_on_i = closure_method(&i_closure, iface, "abstractOnI").expect("I.abstractOnI");
    assert!(!abstract_on_i.is_static);
    assert!(abstract_on_i.is_abstract);

    // On `Sub`, static and private interface methods are excluded, as are private
    // superclass methods, while `Sub`'s own private/static methods and non-private
    // superclass static/instance methods are kept.
    let sub_closure = inherited_method_closure(db, view, sub);
    assert!(sub_closure.complete);
    assert!(closure_method(&sub_closure, iface, "staticOnI").is_none());
    assert!(closure_method(&sub_closure, iface, "privateOnI").is_none());
    assert!(closure_method(&sub_closure, iface, "privateStaticOnI").is_none());
    assert!(closure_method(&sub_closure, iface, "defaultOnI").is_some());
    assert!(closure_method(&sub_closure, iface, "abstractOnI").is_some());

    assert!(closure_method(&sub_closure, base, "privateOnBase").is_none());
    assert!(closure_method(&sub_closure, base, "privateStaticOnBase").is_none());
    assert!(
        closure_method(&sub_closure, base, "staticOnBase")
            .is_some_and(|m| m.is_static && m.visibility == Visibility::PackagePrivate)
    );
    assert!(closure_method(&sub_closure, base, "protectedOnBase").is_some());
    assert!(closure_method(&sub_closure, base, "publicOnBase").is_some());

    assert!(
        closure_method(&sub_closure, sub, "ownPrivate")
            .is_some_and(|m| m.visibility == Visibility::Private)
    );
    assert!(closure_method(&sub_closure, sub, "ownStatic").is_some_and(|m| m.is_static));
}

#[test]
fn jls_8_4_8_package_private_methods_are_inherited_within_same_package_across_foreign_superclass() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    db.add_java(
        "package p1;\n\
         public class A {\n\
             void pkgA() {}\n\
             protected void protA() {}\n\
             public void pubA() {}\n\
         }\n",
    );
    db.add_java(
        "package p2;\n\
         public interface ForeignIface { void fromForeignIface(); }\n\
         public class B extends p1.A {\n\
             void pkgB() {}\n\
         }\n",
    );
    let (_, p1_file) = db.add_java(
        "package p1;\n\
         public class SamePkgB extends A {\n\
             void pkgSameB() {}\n\
         }\n\
         public class SamePkgC extends SamePkgB implements p2.ForeignIface {\n\
             public void fromForeignIface() {}\n\
         }\n\
         public class C extends p2.B {}\n\
         public class MidP1 extends A {\n\
             void pkgMidP1() {}\n\
         }\n",
    );
    db.add_java(
        "package p2;\n\
         public class ForeignOverMid extends p1.MidP1 {}\n",
    );
    db.add_java(
        "package p1;\n\
         public class DeepThroughForeign extends p2.ForeignOverMid {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, p1_file);

    let a = resolve_type(db, view, "p1", "A");
    let b_foreign = resolve_type(db, view, "p2", "B");
    let c_in_p1 = resolve_type(db, view, "p1", "C");
    let same_pkg_b = resolve_type(db, view, "p1", "SamePkgB");
    let same_pkg_c = resolve_type(db, view, "p1", "SamePkgC");
    let mid_p1 = resolve_type(db, view, "p1", "MidP1");
    let deep_through_foreign = resolve_type(db, view, "p1", "DeepThroughForeign");

    // p1.A -> p2.B -> p1.C: matching javac, p1.C inherits package-private p1.A.pkgA
    // because both live in p1, while p2.B.pkgB stays inaccessible in p1.
    let c_closure = inherited_method_closure(db, view, c_in_p1);
    assert!(c_closure.complete);
    assert!(
        closure_method(&c_closure, a, "pkgA").is_some(),
        "p1.C must inherit package-private p1.A.pkgA across foreign-package p2.B (matching javac)",
    );
    assert!(
        closure_method(&c_closure, b_foreign, "pkgB").is_none(),
        "p1.C must NOT inherit package-private p2.B.pkgB",
    );
    assert!(
        closure_method(&c_closure, a, "protA").is_some(),
        "p1.C must still inherit protected p1.A.protA across p2.B",
    );
    assert!(
        closure_method(&c_closure, a, "pubA").is_some(),
        "p1.C must still inherit public p1.A.pubA across p2.B",
    );

    // p1.A -> p1.SamePkgB -> p1.SamePkgC (even when also implementing p2.ForeignIface).
    let same_closure = inherited_method_closure(db, view, same_pkg_c);
    assert!(same_closure.complete);
    assert!(
        closure_method(&same_closure, a, "pkgA").is_some(),
        "p1.SamePkgC must inherit package-private p1.A.pkgA along an unbroken p1 chain",
    );
    assert!(closure_method(&same_closure, same_pkg_b, "pkgSameB").is_some());

    // 4-level chain p1.A -> p1.MidP1 -> p2.ForeignOverMid -> p1.DeepThroughForeign:
    // both p1.A.pkgA and p1.MidP1.pkgMidP1 remain visible within p1 (matching javac).
    let deep_closure = inherited_method_closure(db, view, deep_through_foreign);
    assert!(deep_closure.complete);
    assert!(closure_method(&deep_closure, a, "pkgA").is_some());
    assert!(closure_method(&deep_closure, mid_p1, "pkgMidP1").is_some());
    assert!(closure_method(&deep_closure, a, "protA").is_some());
}
