// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for is_value_based, type_param_requires_identity, and param_requires_identity.

use super::*;

#[test]
fn value_based_where_identity_expected_finds_nested_and_handles_deep_arrays() {
    let mut db = TestDb::new();
    let (_, file) = db.add_java(
        "@jdk.internal.ValueBased final class Val {}\n\
             class Plain {}\n\
             class Holder<@jdk.internal.RequiresIdentity T> {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);
    let val_id = resolve_type_id_in_view(db, view, "", "Val").expect("Val");
    let plain_id = resolve_type_id_in_view(db, view, "", "Plain").expect("Plain");
    let holder_id = resolve_type_id_in_view(db, view, "", "Holder").expect("Holder");

    let val_ty = applied(db, val_id);
    let plain_ty = applied(db, plain_id);
    let holder_val = applied_args(db, holder_id, [TypeArg::Invariant(val_ty)]);
    let holder_plain = applied_args(db, holder_id, [TypeArg::Invariant(plain_ty)]);

    assert_eq!(
        value_based_where_identity_expected(db, view, holder_val),
        Some(val_ty)
    );
    assert_eq!(
        value_based_where_identity_expected(
            db,
            view,
            Type::new(db, TypeKind::Array(holder_val), Nullability::NotNull)
        ),
        Some(val_ty)
    );
    assert_eq!(
        value_based_where_identity_expected(db, view, holder_plain),
        None
    );

    // Exact depth cap boundary (MAX_DEPTH = 64):
    // 63 array wrappers place Holder<Val> at depth 63 (< 64) -> found.
    let mut at_limit = holder_val;
    for _ in 0..63 {
        at_limit = Type::new(db, TypeKind::Array(at_limit), Nullability::NotNull);
    }
    assert_eq!(
        value_based_where_identity_expected(db, view, at_limit),
        Some(val_ty)
    );

    // 64 array wrappers place Holder<Val> at depth 64 (>= 64) -> skipped.
    let over_limit = Type::new(db, TypeKind::Array(at_limit), Nullability::NotNull);
    assert_eq!(
        value_based_where_identity_expected(db, view, over_limit),
        None
    );

    // Deeply nested arrays well beyond the depth cap terminate cleanly.
    let mut deep = holder_val;
    for _ in 0..100 {
        deep = Type::new(db, TypeKind::Array(deep), Nullability::NotNull);
    }
    assert_eq!(value_based_where_identity_expected(db, view, deep), None);
}

#[test]
fn param_requires_identity_detects_source_and_local_class_params() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    let (_, file) = db.add_java(
        "class Host {\n\
                 void top(@jdk.internal.RequiresIdentity Object a, Object b) {\n\
                     class Local {\n\
                         void inner(@jdk.internal.RequiresIdentity Object x, Object y) {}\n\
                     }\n\
                 }\n\
             }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);
    let host = resolve_type_id_in_view(db, view, "", "Host").expect("Host");
    assert!(param_requires_identity(db, file, host, 0, 0));
    assert!(!param_requires_identity(db, file, host, 0, 1));

    let func = FunctionLoc::of_member(db, file, ItemLoc::top_level(0), 0);
    let bwsm = function_body(db, func);
    let local = local_class_type_id(db, &bwsm.body, func, 0).expect("Local");
    assert!(param_requires_identity(db, file, local, 0, 0));
    assert!(!param_requires_identity(db, file, local, 0, 1));
}

#[test]
fn is_value_based_covers_qualified_imports_same_package_shadowing_and_non_source() {
    let mut fixture = TestDb::new();
    fixture.add_java("package other; public @interface ValueBased {}");
    let (_, qual_file) = fixture.add_java(
        "package p1;
         @jdk.internal.ValueBased final class Qualified {}
         final class Plain {}",
    );
    let (_, single_imp_file) = fixture.add_java(
        "package p2;
         import jdk.internal.ValueBased;
         @ValueBased final class SingleImported {}",
    );
    let (_, star_imp_file) = fixture.add_java(
        "package p3;
         import jdk.internal.*;
         @ValueBased final class StarImported {}",
    );
    let (_, same_pkg_file) = fixture.add_java(
        "package jdk.internal;
         @ValueBased final class SamePackage {}",
    );
    let (_, shadow_imp_file) = fixture.add_java(
        "package p4;
         import other.ValueBased;
         import jdk.internal.*;
         @ValueBased final class ShadowedByImport {}",
    );
    let (_, shadow_local_file) = fixture.add_java(
        "package p5;
         import jdk.internal.*;
         @interface ValueBased {}
         @ValueBased final class ShadowedBySamePackage {}",
    );
    let (_, kt_alias_file) = fixture.add_kotlin(
        "package p6
         import jdk.internal.ValueBased as VB
         @VB class KotlinAliased",
    );
    fixture.seal_workspace();
    let db = fixture.db();

    let qual_view = ClassViewKey::of_file(db, qual_file);
    let qualified = resolve_type_id_in_view(db, qual_view, "p1", "Qualified").expect("Qualified");
    let plain = resolve_type_id_in_view(db, qual_view, "p1", "Plain").expect("Plain");
    assert!(is_value_based(db, qual_view, qualified));
    assert!(!is_value_based(db, qual_view, plain));

    let single_view = ClassViewKey::of_file(db, single_imp_file);
    let single =
        resolve_type_id_in_view(db, single_view, "p2", "SingleImported").expect("SingleImported");
    assert!(is_value_based(db, single_view, single));

    let star_view = ClassViewKey::of_file(db, star_imp_file);
    let star = resolve_type_id_in_view(db, star_view, "p3", "StarImported").expect("StarImported");
    assert!(is_value_based(db, star_view, star));

    let same_pkg_view = ClassViewKey::of_file(db, same_pkg_file);
    let same_pkg = resolve_type_id_in_view(db, same_pkg_view, "jdk.internal", "SamePackage")
        .expect("SamePackage");
    assert!(is_value_based(db, same_pkg_view, same_pkg));

    // Shadowed by an actual non-jdk.internal ValueBased annotation -> false.
    let shadow_imp_view = ClassViewKey::of_file(db, shadow_imp_file);
    let shadowed_imp = resolve_type_id_in_view(db, shadow_imp_view, "p4", "ShadowedByImport")
        .expect("ShadowedByImport");
    assert!(!is_value_based(db, shadow_imp_view, shadowed_imp));

    let shadow_local_view = ClassViewKey::of_file(db, shadow_local_file);
    let shadowed_local =
        resolve_type_id_in_view(db, shadow_local_view, "p5", "ShadowedBySamePackage")
            .expect("ShadowedBySamePackage");
    assert!(!is_value_based(db, shadow_local_view, shadowed_local));

    // Kotlin aliased import of jdk.internal.ValueBased -> true.
    let kt_view = ClassViewKey::of_file(db, kt_alias_file);
    let kt_aliased =
        resolve_type_id_in_view(db, kt_view, "p6", "KotlinAliased").expect("KotlinAliased");
    assert!(is_value_based(db, kt_view, kt_aliased));

    // Error origin is never value-based.
    let err_id = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("p1", &["Missing"]),
    );
    assert!(!is_value_based(db, qual_view, err_id));
}

#[test]
fn is_value_based_reads_bytecode_annotations_from_jdk() {
    let mut fixture = TestDb::new();
    install_identity_classpath(&mut fixture);
    let (_, file) = fixture.add_java("package p; class C {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, file);

    let integer_id = resolve_type_id_in_view(db, view, "java.lang", "Integer").expect("Integer");
    let optional_id = resolve_type_id_in_view(db, view, "java.util", "Optional").expect("Optional");
    let string_id = resolve_type_id_in_view(db, view, "java.lang", "String").expect("String");
    let object_id = resolve_type_id_in_view(db, view, "java.lang", "Object").expect("Object");
    let list_id = resolve_type_id_in_view(db, view, "java.util", "List").expect("List");

    assert!(is_value_based(db, view, integer_id));
    assert!(is_value_based(db, view, optional_id));
    assert!(!is_value_based(db, view, string_id));
    assert!(!is_value_based(db, view, object_id));

    assert!(is_value_based_class(db, view, applied(db, integer_id)));
    assert!(!is_value_based_class(db, view, applied(db, string_id)));
    assert!(!type_param_requires_identity(db, view, list_id, 0));
}

#[test]
fn type_param_requires_identity_covers_class_method_nested_unannotated_and_oob() {
    let mut fixture = TestDb::new();
    fixture.add_java("package other; public @interface RequiresIdentity {}");
    let (_, file) = fixture.add_java(
        "package p;
         import jdk.internal.RequiresIdentity;
         class Box<@RequiresIdentity T, U> {
             <@RequiresIdentity A, B> void m(A a, B b) {}
             class Nested {
                 <@jdk.internal.RequiresIdentity N, M> void nm(N n, M m) {}
             }
         }",
    );
    let (_, shadow_file) = fixture.add_java(
        "package p2;
         import other.RequiresIdentity;
         import jdk.internal.*;
         class ShadowBox<@RequiresIdentity T> {}",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, file);
    let shadow_view = ClassViewKey::of_file(db, shadow_file);

    let box_id = resolve_type_id_in_view(db, view, "p", "Box").expect("Box");
    assert!(type_param_requires_identity(db, view, box_id, 0));
    assert!(!type_param_requires_identity(db, view, box_id, 1));
    assert!(!type_param_requires_identity(db, view, box_id, 2));
    assert!(!type_param_requires_identity(db, view, box_id, 99));

    // Method type params on Box (member 0).
    let m_fn = FunctionLoc::of_member(db, file, ItemLoc::top_level(0), 0);
    let (_, m_owner) = function_type_params(db, m_fn).expect("m type params");
    assert!(type_param_requires_identity(db, view, m_owner, 0));
    assert!(!type_param_requires_identity(db, view, m_owner, 1));
    assert!(!type_param_requires_identity(db, view, m_owner, 5));

    // Method type params on nested class Box.Nested (nesting [1], member 0).
    let nm_fn = FunctionLoc::of_member(db, file, ItemLoc::top_level(0).nested(1), 0);
    let (_, nm_owner) = function_type_params(db, nm_fn).expect("nm type params");
    assert!(type_param_requires_identity(db, view, nm_owner, 0));
    assert!(!type_param_requires_identity(db, view, nm_owner, 1));

    // Shadowed @RequiresIdentity resolves to other.RequiresIdentity -> false.
    let shadow_box =
        resolve_type_id_in_view(db, shadow_view, "p2", "ShadowBox").expect("ShadowBox");
    assert!(!type_param_requires_identity(
        db,
        shadow_view,
        shadow_box,
        0
    ));

    // Error origin returns false.
    let err_owner = TypeId::new(db, DeclOrigin::Error, FqName::from_segments("p", &["Err"]));
    assert!(!type_param_requires_identity(db, view, err_owner, 0));
}

#[test]
fn param_requires_identity_covers_ctors_fields_anonymous_classes_and_bounds() {
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {}");
    fixture.add_java("package other; public @interface RequiresIdentity {}");
    let (_, file) = fixture.add_java(
        "package p;
         import jdk.internal.RequiresIdentity;
         class Host {
             int field = 0;
             Host(@RequiresIdentity Object a, Object b) {}
             void method(@jdk.internal.RequiresIdentity Object x, Object y) {
                 class Local {
                     int localField = 0;
                     Local(@RequiresIdentity Object la, Object lb) {}
                     void lm(@RequiresIdentity Object lx, Object ly) {}
                 }
                 Object anon = new Object() {
                     int anonField = 0;
                     void am(@RequiresIdentity Object ax, Object ay) {}
                 };
             }
         }",
    );
    let (_, shadow_file) = fixture.add_java(
        "package p2;
         import other.RequiresIdentity;
         class ShadowHost {
             void m(@RequiresIdentity Object a) {}
         }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, file);
    let shadow_view = ClassViewKey::of_file(db, shadow_file);

    let host = resolve_type_id_in_view(db, view, "p", "Host").expect("Host");
    // Member 0 is a field -> always false.
    assert!(!param_requires_identity(db, file, host, 0, 0));
    // Member 1 is constructor Host(a, b).
    assert!(param_requires_identity(db, file, host, 1, 0));
    assert!(!param_requires_identity(db, file, host, 1, 1));
    assert!(!param_requires_identity(db, file, host, 1, 2));
    // Member 2 is method(x, y).
    assert!(param_requires_identity(db, file, host, 2, 0));
    assert!(!param_requires_identity(db, file, host, 2, 1));
    // Out-of-bounds member index -> false.
    assert!(!param_requires_identity(db, file, host, 99, 0));

    // Local class members: 0=localField, 1=Local ctor, 2=lm.
    let method_fn = FunctionLoc::of_member(db, file, ItemLoc::top_level(0), 2);
    let bwsm = function_body(db, method_fn);
    let local = local_class_type_id(db, &bwsm.body, method_fn, 0).expect("Local");
    assert!(!param_requires_identity(db, file, local, 0, 0));
    assert!(param_requires_identity(db, file, local, 1, 0));
    assert!(!param_requires_identity(db, file, local, 1, 1));
    assert!(param_requires_identity(db, file, local, 2, 0));
    assert!(!param_requires_identity(db, file, local, 2, 1));
    assert!(!param_requires_identity(db, file, local, 2, 9));
    assert!(!param_requires_identity(db, file, local, 50, 0));

    // Anonymous class members: 0=anonField, 1=am.
    let anon = anonymous_class_type_id(db, method_fn, 0);
    assert!(!param_requires_identity(db, file, anon, 0, 0));
    assert!(param_requires_identity(db, file, anon, 1, 0));
    assert!(!param_requires_identity(db, file, anon, 1, 1));
    assert!(!param_requires_identity(db, file, anon, 1, 5));
    assert!(!param_requires_identity(db, file, anon, 50, 0));

    // Shadowed annotation on source method -> false.
    let shadow_host =
        resolve_type_id_in_view(db, shadow_view, "p2", "ShadowHost").expect("ShadowHost");
    assert!(!param_requires_identity(db, shadow_file, shadow_host, 0, 0));

    // Error origin -> false.
    let err_owner = TypeId::new(db, DeclOrigin::Error, FqName::from_segments("p", &["Err"]));
    assert!(!param_requires_identity(db, file, err_owner, 0, 0));
}
