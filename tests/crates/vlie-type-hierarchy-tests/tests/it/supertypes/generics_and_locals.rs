// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for Kotlin function supertypes, cycles, raw erasure, inner/local substitution, and wildcard variance.

use super::*;

#[test]
fn kotlin_class_implementing_function_type_supertypes() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class F : (Int) -> String {\n\
             override fun invoke(p1: Int): String = \"\"\n\
         }\n\
         class Ext : String.(Int) -> Boolean {\n\
             override fun invoke(p1: String, p2: Int): Boolean = true\n\
         }\n\
         fun host() {\n\
             class LocalFn : (Int) -> String {\n\
                 override fun invoke(p1: Int): String = \"\"\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));

    let f_tid = resolve_type_id_in_view(db, view, "", "F").expect("F");
    let f_supers = parameterized_supertypes(db, view, bare(db, f_tid));
    let fn1 = f_supers
        .iter()
        .find(|t| {
            matches!(t.kind(db), TypeKind::Applied { base, .. }
                if base.fqn(db).package == "kotlin" && base.fqn(db).class_path.as_ref() == ["Function1"])
        })
        .expect("F must have kotlin.Function1<Int, String> in parameterized_supertypes");
    let TypeKind::Applied { args: fn1_args, .. } = fn1.kind(db) else {
        panic!("expected Applied");
    };
    assert_eq!(
        fn1_args.len(),
        2,
        "Function1 takes (Int, String): {fn1_args:?}"
    );
    assert!(matches!(
        &fn1_args[0],
        TypeArg::Invariant(t) if matches!(t.kind(db), TypeKind::Applied { base, .. } if base.fqn(db).class_path.as_ref() == ["Int"])
    ));
    assert!(matches!(
        &fn1_args[1],
        TypeArg::Invariant(t) if matches!(t.kind(db), TypeKind::Applied { base, .. } if base.fqn(db).class_path.as_ref() == ["String"])
    ));

    let ext_tid = resolve_type_id_in_view(db, view, "", "Ext").expect("Ext");
    let ext_supers = parameterized_supertypes(db, view, bare(db, ext_tid));
    let fn2 = ext_supers
        .iter()
        .find(|t| {
            matches!(t.kind(db), TypeKind::Applied { base, .. }
                if base.fqn(db).package == "kotlin" && base.fqn(db).class_path.as_ref() == ["Function2"])
        })
        .expect("Ext must have kotlin.Function2<String, Int, Boolean>");
    let TypeKind::Applied { args: fn2_args, .. } = fn2.kind(db) else {
        panic!("expected Applied");
    };
    assert_eq!(fn2_args.len(), 3);

    // Local Kotlin class implementing a function type.
    let (host_fn, bwsm) = top_level_func(db, sf, |b| !b.local_classes.is_empty());
    let local_fn = find_local(db, host_fn, &bwsm.body, "LocalFn");
    let local_supers = parameterized_supertypes(db, view, bare(db, local_fn));
    assert!(
        local_supers.iter().any(|t| matches!(
            t.kind(db),
            TypeKind::Applied { base, args, .. }
                if base.fqn(db).package == "kotlin"
                    && base.fqn(db).class_path.as_ref() == ["Function1"]
                    && args.len() == 2
        )),
        "LocalFn must inherit kotlin.Function1<Int, String>; got {local_supers:?}"
    );
}

#[test]
fn cyclic_inheritance_terminates_cleanly() {
    let (mut db, sf) = TestDb::single_java(
        "class Self extends Self {}\n\
         class A extends B {}\n\
         class B extends A {}\n\
         class GenA<T> extends GenB<T> {}\n\
         class GenB<T> extends GenA<T> {}\n\
         interface Cyc1 extends Cyc2 {}\n\
         interface Cyc2 extends Cyc1 {}\n\
         class Item {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));

    for name in ["Self", "A", "B", "Cyc1", "Cyc2"] {
        let tid = resolve_type_id(db, "", name).unwrap();
        let supers = parameterized_supertypes(db, view, bare(db, tid));
        assert!(
            supers.len() <= 3,
            "cycle for {name} must stay bounded: {supers:?}"
        );
        assert!(supertypes_resolved(db, view, tid));
    }

    let gen_a = resolve_type_id(db, "", "GenA").unwrap();
    let gen_b = resolve_type_id(db, "", "GenB").unwrap();
    let item = bare(db, resolve_type_id(db, "", "Item").unwrap());
    let supers =
        parameterized_supertypes(db, view, applied(db, gen_a, vec![TypeArg::Invariant(item)]));
    assert!(
        supers.iter().any(|t| matches!(
            t.kind(db),
            TypeKind::Applied { base, args, .. } if *base == gen_b && args.len() == 1
        )),
        "GenA<Item> must reach GenB<Item> and terminate: {supers:?}"
    );
}

#[test]
fn raw_class_supertypes_erase_in_java_view_but_preserve_concrete_args_in_kotlin_view() {
    let mut db = TestDb::new();
    let (_, java_file) = db.add_java(
        "package p;\n\
         public class Tag {}\n\
         public interface Scale<T> {}\n\
         public class Fixed implements Scale<Tag> {}\n\
         public class GenericSub<E> extends Fixed {}\n\
         public class RawSub extends GenericSub {}\n",
    );
    let (_, kotlin_file) = db.add_kotlin("package p\nclass KotlinReader\n");
    db.seal_workspace();
    let db = db.db();

    let java_view = ClassViewKey::of_file(db, java_file);
    let kotlin_view = ClassViewKey::of_file(db, kotlin_file);
    let scale = resolve_type_id(db, "p", "Scale").unwrap();
    let tag = resolve_type_id(db, "p", "Tag").unwrap();
    let generic_sub = resolve_type_id(db, "p", "GenericSub").unwrap();
    let raw_sub = resolve_type_id(db, "p", "RawSub").unwrap();

    // Raw `GenericSub` (no type args) in Java view erases every supertype including `Scale` (JLS 4.8).
    let java_supers = parameterized_supertypes(db, java_view, bare(db, generic_sub));
    let java_scale = java_supers
        .iter()
        .find(|t| matches!(t.kind(db), TypeKind::Applied { base, .. } if *base == scale))
        .expect("Scale in Java supertypes of raw GenericSub");
    assert!(
        matches!(java_scale.kind(db), TypeKind::Applied { args, .. } if args.is_empty()),
        "Java view must erase Scale<Tag> on raw GenericSub; got {java_scale:?}"
    );

    // Raw intermediate clause `RawSub extends GenericSub` also erases `Scale` in Java view.
    let raw_sub_java = parameterized_supertypes(db, java_view, bare(db, raw_sub));
    let raw_sub_scale = raw_sub_java
        .iter()
        .find(|t| matches!(t.kind(db), TypeKind::Applied { base, .. } if *base == scale))
        .expect("Scale in Java supertypes of RawSub");
    assert!(
        matches!(raw_sub_scale.kind(db), TypeKind::Applied { args, .. } if args.is_empty()),
        "Java view must erase Scale through raw intermediate GenericSub; got {raw_sub_scale:?}"
    );

    // In Kotlin view (`erases_raw_supertypes == false`), `Fixed implements Scale<Tag>`
    // keeps its concrete argument `Tag` even below raw `GenericSub`.
    let kotlin_supers = parameterized_supertypes(db, kotlin_view, bare(db, generic_sub));
    let kotlin_scale = kotlin_supers
        .iter()
        .find(|t| matches!(t.kind(db), TypeKind::Applied { base, .. } if *base == scale))
        .expect("Scale in Kotlin supertypes of GenericSub");
    assert!(
        matches!(
            kotlin_scale.kind(db),
            TypeKind::Applied { args, .. }
                if args.len() == 1
                    && matches!(&args[0], TypeArg::Invariant(t)
                        if matches!(t.kind(db), TypeKind::Applied { base, .. } if *base == tag))
        ),
        "Kotlin view must keep concrete Scale<Tag> on raw GenericSub; got {kotlin_scale:?}"
    );
}

#[test]
fn inner_class_supertypes_substitute_outer_enclosing_type_arguments() {
    let (mut db, sf) = TestDb::single_java(
        "class Item {}\n\
         class Outer<T> {\n\
             class Inner<U> {}\n\
             class Sub extends Inner<T> {}\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let item = bare(db, resolve_type_id(db, "", "Item").unwrap());
    let outer = resolve_type_id(db, "", "Outer").unwrap();
    let inner = declared_nested_type_id(db, outer, "Inner").unwrap();
    let sub = declared_nested_type_id(db, outer, "Sub").unwrap();

    let outer_of_item = applied(db, outer, vec![TypeArg::Invariant(item)]);
    let sub_ty = Type::new(
        db,
        TypeKind::Applied {
            base: sub,
            args: Box::new([]),
            outer: Some(outer_of_item),
        },
        Nullability::NotNull,
    );
    let supers = parameterized_supertypes(db, view, sub_ty);
    let found = supers
        .iter()
        .find(|t| matches!(t.kind(db), TypeKind::Applied { base, .. } if *base == inner))
        .expect("Outer<Item>.Inner<Item> must be in Outer<Item>.Sub supertypes");
    let TypeKind::Applied {
        args,
        outer: sup_outer,
        ..
    } = found.kind(db)
    else {
        panic!("expected Applied");
    };
    assert_eq!(args.as_ref(), &[TypeArg::Invariant(item)]);
    assert_eq!(*sup_outer, Some(outer_of_item));
}

#[test]
fn local_supertypes_preserves_wildcard_variance_on_generic_local_class() {
    // Regression test: generic local `class Box<T> extends Parent<T> {}`
    // applied as `Box<? extends Val>`, `Box<? super Val>`, and `Box<?>`
    // must produce `Parent<? extends Val>`, `Parent<? super Val>`, and
    // `Parent<?>` rather than erasing wildcards to `Invariant(Val)`/`Invariant(Object)`.
    let mut db = TestDb::new();
    let _ = db.add_java("package java.lang; public class Object {}");
    let (sf, file) = db.add_java(
        "class Val {}\n\
         class Parent<T> {}\n\
         class CovParent<T> {}\n\
         class ContraParent<T> {}\n\
         class Host {\n\
             void m() {\n\
                 class Box<T> extends Parent<T> {}\n\
                 class CovBox<T> extends CovParent<? extends T> {}\n\
                 class ContraBox<T> extends ContraParent<? super T> {}\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);
    let val_tid = resolve_type_id(db, "", "Val").unwrap();
    let val_ty = bare(db, val_tid);
    let parent_tid = resolve_type_id(db, "", "Parent").unwrap();
    let cov_parent_tid = resolve_type_id(db, "", "CovParent").unwrap();
    let contra_parent_tid = resolve_type_id(db, "", "ContraParent").unwrap();

    let (func, bwsm) = top_level_func(db, sf, |b| !b.local_classes.is_empty());
    let box_tid = find_local(db, func, &bwsm.body, "Box");
    let cov_box_tid = find_local(db, func, &bwsm.body, "CovBox");
    let contra_box_tid = find_local(db, func, &bwsm.body, "ContraBox");

    let parent_arg = |local_tid, target_tid, arg| {
        let local_ty = applied(db, local_tid, vec![arg]);
        parameterized_supertypes(db, view, local_ty)
            .iter()
            .find_map(|s| match s.kind(db) {
                TypeKind::Applied { base, args, .. } if *base == target_tid => {
                    args.first().cloned()
                }
                _ => None,
            })
            .expect("target parent in parameterized_supertypes")
    };

    let val_platform = val_ty.with_platform_occurrence(db);

    // Direct forwarding `class Box<T> extends Parent<T>`
    assert_eq!(
        parent_arg(box_tid, parent_tid, TypeArg::Covariant(val_ty)),
        TypeArg::Covariant(val_platform),
        "Box<? extends Val> must yield Parent<? extends Val>"
    );
    assert_eq!(
        parent_arg(box_tid, parent_tid, TypeArg::Contravariant(val_ty)),
        TypeArg::Contravariant(val_platform),
        "Box<? super Val> must yield Parent<? super Val>"
    );
    assert_eq!(
        parent_arg(box_tid, parent_tid, TypeArg::Star),
        TypeArg::Star,
        "Box<?> must yield Parent<?>"
    );
    assert_eq!(
        parent_arg(box_tid, parent_tid, TypeArg::Invariant(val_ty)),
        TypeArg::Invariant(val_platform),
    );

    // Nested covariant position `class CovBox<T> extends CovParent<? extends T>`
    assert_eq!(
        parent_arg(cov_box_tid, cov_parent_tid, TypeArg::Covariant(val_ty)),
        TypeArg::Covariant(val_platform),
    );
    assert_eq!(
        parent_arg(cov_box_tid, cov_parent_tid, TypeArg::Contravariant(val_ty)),
        TypeArg::Star,
    );
    assert_eq!(
        parent_arg(cov_box_tid, cov_parent_tid, TypeArg::Star),
        TypeArg::Star,
    );

    // Nested contravariant position `class ContraBox<T> extends ContraParent<? super T>`
    assert_eq!(
        parent_arg(
            contra_box_tid,
            contra_parent_tid,
            TypeArg::Contravariant(val_ty)
        ),
        TypeArg::Contravariant(val_platform),
    );
    assert_eq!(
        parent_arg(
            contra_box_tid,
            contra_parent_tid,
            TypeArg::Covariant(val_ty)
        ),
        TypeArg::Star,
    );
    assert_eq!(
        parent_arg(contra_box_tid, contra_parent_tid, TypeArg::Star),
        TypeArg::Star,
    );
}

#[test]
fn raw_local_class_erases_supertypes_in_java_and_local_enum_extends_enum_of_self() {
    let mut db = TestDb::new();
    let _ = db.add_java(
        "package java.lang;\n\
         public class Object {}\n\
         public abstract class Enum<E extends Enum<E>> {}\n",
    );
    let (sf, file) = db.add_java(
        "class Parent<T> {}\n\
         class Host {\n\
             void m() {\n\
                 class Box<T> extends Parent<T> {}\n\
                 enum LocalColor { RED }\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);
    let parent_tid = resolve_type_id(db, "", "Parent").unwrap();
    let enum_tid = resolve_type_id(db, "java.lang", "Enum").unwrap();

    let (func, bwsm) = top_level_func(db, sf, |b| !b.local_classes.is_empty());
    let box_tid = find_local(db, func, &bwsm.body, "Box");
    let local_color = find_local(db, func, &bwsm.body, "LocalColor");

    // Raw local class `Box` (no args) erases `Parent<T>` to raw `Parent`.
    let raw_supers = parameterized_supertypes(db, view, bare(db, box_tid));
    let raw_parent = raw_supers
        .iter()
        .find(|t| matches!(t.kind(db), TypeKind::Applied { base, .. } if *base == parent_tid))
        .expect("Parent in raw Box supertypes");
    assert!(
        matches!(raw_parent.kind(db), TypeKind::Applied { args, .. } if args.is_empty()),
        "raw local Box must erase Parent<T> to raw Parent; got {raw_parent:?}"
    );

    // Local enum implicitly extends `java.lang.Enum<LocalColor>`.
    let enum_supers = parameterized_supertypes(db, view, bare(db, local_color));
    let enum_sup = enum_supers
        .iter()
        .find(|t| matches!(t.kind(db), TypeKind::Applied { base, .. } if *base == enum_tid))
        .expect("Enum<LocalColor> in LocalColor supertypes");
    assert!(
        matches!(
            enum_sup.kind(db),
            TypeKind::Applied { args, .. }
                if args.as_ref() == [TypeArg::Invariant(bare(db, local_color))]
        ),
        "expected Enum<LocalColor>, got {enum_sup:?}"
    );
}

#[test]
fn wildcard_bound_with_multiple_intersection_bounds_projects_intersection_into_supertype() {
    let (mut db, _) = TestDb::single_java(
        "interface A {}\n\
         interface B {}\n\
         interface Y<T> {}\n\
         class N<C extends A & B> implements Y<C> {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let a = resolve_type_id(db, "", "A").unwrap();
    let b = resolve_type_id(db, "", "B").unwrap();
    match super::parameterized::y_arg_of_wildcard_class(db, "N", 1) {
        TypeArg::Covariant(bound) => match bound.kind(db) {
            TypeKind::Intersection(parts) => {
                assert_eq!(parts.len(), 2);
                assert!(matches!(parts[0].kind(db), TypeKind::Applied { base, .. } if *base == a));
                assert!(matches!(parts[1].kind(db), TypeKind::Applied { base, .. } if *base == b));
            }
            other => panic!("expected Intersection(A, B), got {other:?}"),
        },
        other => panic!("expected Covariant(A & B), got {other:?}"),
    }
}

#[test]
fn parameterized_supertypes_handles_non_applied_kinds_and_transient_capture() {
    let (mut db, _) = TestDb::single_java(
        "interface Base<T> {}\n\
         class Sub<T> implements Base<T> {}\n\
         class Item {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let item = bare(db, resolve_type_id(db, "", "Item").unwrap());
    let sub = resolve_type_id(db, "", "Sub").unwrap();
    let base = resolve_type_id(db, "", "Base").unwrap();

    // Non-applied kinds return empty.
    for ty in [
        Type::new(db, TypeKind::Array(item), Nullability::NotNull),
        Type::new(
            db,
            TypeKind::Function {
                receiver: None,
                params: Box::new([item]),
                ret: item,
                suspend: false,
            },
            Nullability::NotNull,
        ),
        Type::new(
            db,
            TypeKind::TypeParam {
                owner: sub,
                index: 0,
            },
            Nullability::NotNull,
        ),
        Type::new(db, TypeKind::Never, Nullability::NotNull),
        Type::new(
            db,
            TypeKind::IntegerLiteral(IntegerConstant {
                value: Some(1),
                unsigned: false,
            }),
            Nullability::NotNull,
        ),
    ] {
        assert!(parameterized_supertypes(db, ClassViewKey::POOL, ty).is_empty());
    }

    // Transient capture argument bypasses Salsa memo cleanly and propagates into supertype.
    let cap = Type::new(
        db,
        TypeKind::Captured {
            owner: sub,
            index: 0,
            upper: item,
            lower: None,
            site: CaptureSite::Receiver,
            siblings: Box::new([]),
        },
        Nullability::NotNull,
    );
    let sub_of_cap = applied(db, sub, vec![TypeArg::Invariant(cap)]);
    assert!(sub_of_cap.has_transient_capture(db));
    let supers = parameterized_supertypes(db, ClassViewKey::POOL, sub_of_cap);
    assert!(
        supers.iter().any(|t| matches!(
            t.kind(db),
            TypeKind::Applied { base: b, args, .. }
                if *b == base && args.as_ref() == [TypeArg::Invariant(cap)]
        )),
        "transient capture must propagate to Base<CAP>; got {supers:?}"
    );
}

#[test]
fn local_supertypes_substitutes_array_and_nested_applied_type_args() {
    let mut db = TestDb::new();
    let _ = db.add_java("package java.lang; public class Object {}");
    let (sf, file) = db.add_java(
        "class Val {}\n\
         class Wrap<X> {}\n\
         class Parent<T> {}\n\
         class Host {\n\
             void m() {\n\
                 class ArrBox<T> extends Parent<T[]> {}\n\
                 class WrapBox<T> extends Parent<Wrap<T>> {}\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let val = bare(db, resolve_type_id(db, "", "Val").unwrap());
    let wrap = resolve_type_id(db, "", "Wrap").unwrap();
    let parent = resolve_type_id(db, "", "Parent").unwrap();
    let obj = resolve_type_id(db, "java.lang", "Object").unwrap();

    let (func, bwsm) = top_level_func(db, sf, |b| !b.local_classes.is_empty());
    let arr_box = find_local(db, func, &bwsm.body, "ArrBox");
    let wrap_box = find_local(db, func, &bwsm.body, "WrapBox");

    let parent_arg = |local_tid, arg| {
        parameterized_supertypes(db, view, applied(db, local_tid, vec![arg]))
            .iter()
            .find_map(|s| match s.kind(db) {
                TypeKind::Applied { base, args, .. } if *base == parent => args.first().cloned(),
                _ => None,
            })
            .expect("Parent supertype")
    };

    // `ArrBox<Val>` -> `Parent<Val[]>`.
    assert!(matches!(
        parent_arg(arr_box, TypeArg::Invariant(val)),
        TypeArg::Invariant(t) if matches!(t.kind(db), TypeKind::Array(elem) if matches!(elem.kind(db), TypeKind::Applied { base, .. } if *base == resolve_type_id(db, "", "Val").unwrap()))
    ));
    // `ArrBox<?>` -> `Parent<Object[]>` (top-level T in array element falls back to Object).
    assert!(matches!(
        parent_arg(arr_box, TypeArg::Star),
        TypeArg::Invariant(t) if matches!(t.kind(db), TypeKind::Array(elem) if matches!(elem.kind(db), TypeKind::Applied { base, .. } if *base == obj))
    ));
    // `WrapBox<? extends Val>` -> `Parent<Wrap<? extends Val!>>`.
    let val_platform = val.with_platform_occurrence(db);
    assert!(matches!(
        parent_arg(wrap_box, TypeArg::Covariant(val)),
        TypeArg::Invariant(t)
            if matches!(t.kind(db), TypeKind::Applied { base, args, .. }
                if *base == wrap && args.as_ref() == [TypeArg::Covariant(val_platform)])
    ));
}

#[test]
fn local_supertypes_preserves_nullable_and_platform_occurrence_nullability() {
    let mut db = TestDb::new();
    let _ = db.add_java("package java.lang; public class Object {}");
    let (kt_sf, kt_file) = db.add_kotlin(
        "class Item\n\
         class Wrap<X>\n\
         open class Box<X>\n\
         fun host() {\n\
             class NullableLocal<T> : Box<T?>()\n\
             class NestedNullableLocal<T> : Box<Wrap<T?>>()\n\
             class OutNullableLocal<T> : Box<out T?>()\n\
             class InNullableLocal<T> : Box<in T?>()\n\
         }\n",
    );
    let (java_sf, java_file) = db.add_java(
        "class JItem {}\n\
         class JBox<X> {}\n\
         class JHost {\n\
             void host() {\n\
                 class PlatformLocal<T> extends JBox<T> {}\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();

    // Kotlin: nullable occurrences `T?` stay `Nullability::Nullable` even when
    // instantiated with a `NotNull` argument.
    let kt_view = ClassViewKey::of_file(db, kt_file);
    let item_tid = resolve_type_id_in_view(db, kt_view, "", "Item").unwrap();
    let wrap_tid = resolve_type_id_in_view(db, kt_view, "", "Wrap").unwrap();
    let box_tid = resolve_type_id_in_view(db, kt_view, "", "Box").unwrap();
    let item_not_null = bare(db, item_tid);
    let item_nullable = item_not_null.or_null(db);

    let (kt_func, kt_bwsm) = top_level_func(db, kt_sf, |b| !b.local_classes.is_empty());
    let nullable_local = find_local(db, kt_func, &kt_bwsm.body, "NullableLocal");
    let nested_nullable_local = find_local(db, kt_func, &kt_bwsm.body, "NestedNullableLocal");
    let out_nullable_local = find_local(db, kt_func, &kt_bwsm.body, "OutNullableLocal");
    let in_nullable_local = find_local(db, kt_func, &kt_bwsm.body, "InNullableLocal");

    let kt_box_arg = |local_tid, arg| {
        parameterized_supertypes(db, kt_view, applied(db, local_tid, vec![arg]))
            .iter()
            .find_map(|s| match s.kind(db) {
                TypeKind::Applied { base, args, .. } if *base == box_tid => args.first().cloned(),
                _ => None,
            })
            .expect("Box supertype")
    };

    assert_eq!(
        kt_box_arg(nullable_local, TypeArg::Invariant(item_not_null)),
        TypeArg::Invariant(item_nullable),
        "NullableLocal<Item> must preserve `T?` as Item?"
    );
    assert_eq!(
        kt_box_arg(nullable_local, TypeArg::Covariant(item_not_null)),
        TypeArg::Covariant(item_nullable),
        "NullableLocal<out Item> must preserve `T?` as out Item?"
    );
    assert_eq!(
        kt_box_arg(out_nullable_local, TypeArg::Invariant(item_not_null)),
        TypeArg::Covariant(item_nullable),
        "OutNullableLocal<Item> must preserve `out T?` as out Item?"
    );
    assert_eq!(
        kt_box_arg(in_nullable_local, TypeArg::Invariant(item_not_null)),
        TypeArg::Contravariant(item_nullable),
        "InNullableLocal<Item> must preserve `in T?` as in Item?"
    );
    assert!(matches!(
        kt_box_arg(nested_nullable_local, TypeArg::Invariant(item_not_null)),
        TypeArg::Invariant(t)
            if matches!(t.kind(db), TypeKind::Applied { base, args, .. }
                if *base == wrap_tid && args.as_ref() == [TypeArg::Invariant(item_nullable)])
    ));

    // Java: platform (`Unknown`) occurrence `T` yields platform nullability for a
    // `NotNull` argument, without overwriting an already-`Nullable` argument.
    let java_view = ClassViewKey::of_file(db, java_file);
    let jitem_tid = resolve_type_id_in_view(db, java_view, "", "JItem").unwrap();
    let jbox_tid = resolve_type_id_in_view(db, java_view, "", "JBox").unwrap();
    let jitem_not_null = bare(db, jitem_tid);
    let jitem_platform = jitem_not_null.with_platform_occurrence(db);
    let jitem_nullable = jitem_not_null.or_null(db);

    let (java_func, java_bwsm) = top_level_func(db, java_sf, |b| !b.local_classes.is_empty());
    let platform_local = find_local(db, java_func, &java_bwsm.body, "PlatformLocal");

    let jbox_arg = |arg| {
        parameterized_supertypes(db, java_view, applied(db, platform_local, vec![arg]))
            .iter()
            .find_map(|s| match s.kind(db) {
                TypeKind::Applied { base, args, .. } if *base == jbox_tid => args.first().cloned(),
                _ => None,
            })
            .expect("JBox supertype")
    };

    assert_eq!(
        jbox_arg(TypeArg::Invariant(jitem_not_null)),
        TypeArg::Invariant(jitem_platform),
        "PlatformLocal<JItem> must preserve platform nullability"
    );
    assert_eq!(
        jbox_arg(TypeArg::Invariant(jitem_nullable)),
        TypeArg::Invariant(jitem_nullable),
        "PlatformLocal<JItem?> must not overwrite Nullable with Unknown"
    );
}
