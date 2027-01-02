// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for direct_supertypes, resolve_direct_supertypes, supertypes_resolved, hierarchy_resolved, and comparison_hierarchy_resolved.

use super::*;

#[test]
fn direct_supertypes_java_class_interface_enum_and_order() {
    let mut db = TestDb::new();
    let _ = db.add_java(
        "package java.lang;\n\
         public class Object {}\n\
         public abstract class Enum<E extends Enum<E>> {}\n",
    );
    let (_, file) = db.add_java(
        "package p;\n\
         interface I1 {}\n\
         interface I2 {}\n\
         interface SubI extends I1, I2 {}\n\
         class Base {}\n\
         class Child extends Base implements I1, I2 {}\n\
         enum Color { RED, GREEN }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);
    let tid = |pkg, name| resolve_type_id_in_view(db, view, pkg, name).expect(name);

    let obj = tid("java.lang", "Object");
    let enum_tid = tid("java.lang", "Enum");
    let i1 = tid("p", "I1");
    let i2 = tid("p", "I2");
    let sub_i = tid("p", "SubI");
    let base = tid("p", "Base");
    let child = tid("p", "Child");
    let color = tid("p", "Color");

    assert_eq!(direct_supertypes(db, view, child), vec![base, i1, i2]);
    assert_eq!(direct_supertypes(db, view, base), vec![obj]);
    assert_eq!(direct_supertypes(db, view, sub_i), vec![i1, i2]);
    assert_eq!(direct_supertypes(db, view, color), vec![enum_tid]);

    let child_direct = resolve_direct_supertypes(db, view, child);
    assert!(child_direct.complete);
    assert_eq!(child_direct.ids, vec![base, i1, i2]);

    assert!(supertypes_resolved(db, view, child));
    assert!(supertypes_resolved(db, view, sub_i));
    assert!(supertypes_resolved(db, view, color));
}

#[test]
fn direct_supertypes_kotlin_class_interface_enum_and_object() {
    let (mut db, sf) = TestDb::single_kotlin(
        "package k\n\
         interface Alpha\n\
         interface Beta\n\
         open class Base\n\
         class Impl : Base(), Alpha, Beta\n\
         object Singleton : Alpha\n\
         enum class Kind { ONE, TWO }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let tid = |name| resolve_type_id_in_view(db, view, "k", name).expect(name);

    let alpha = tid("Alpha");
    let beta = tid("Beta");
    let base = tid("Base");
    let impl_tid = tid("Impl");
    let singleton = tid("Singleton");
    let kind = tid("Kind");

    let impl_supers = direct_supertypes(db, view, impl_tid);
    assert_eq!(impl_supers, vec![base, alpha, beta]);
    assert!(direct_supertypes(db, view, singleton).contains(&alpha));
    assert!(supertypes_resolved(db, view, impl_tid));
    assert!(supertypes_resolved(db, view, singleton));
    assert!(supertypes_resolved(db, view, kind));
}

#[test]
fn supertypes_resolved_and_hierarchy_resolved_detect_transitive_missing_supertype() {
    let (mut db, sf) = TestDb::single_java(
        "class Broken extends Missing {}\n\
         class Mid extends Broken {}\n\
         class Leaf extends Mid {}\n\
         class Healthy {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let broken = resolve_type_id(db, "", "Broken").unwrap();
    let mid = resolve_type_id(db, "", "Mid").unwrap();
    let leaf = resolve_type_id(db, "", "Leaf").unwrap();
    let healthy = resolve_type_id(db, "", "Healthy").unwrap();

    // Direct supertypes of Mid and Leaf resolve completely, while Broken's does not.
    assert!(!resolve_direct_supertypes(db, view, broken).complete);
    assert!(resolve_direct_supertypes(db, view, mid).complete);
    assert!(resolve_direct_supertypes(db, view, leaf).complete);

    // Transitive resolution catches the gap at Broken.
    assert!(!supertypes_resolved(db, view, broken));
    assert!(!supertypes_resolved(db, view, mid));
    assert!(!supertypes_resolved(db, view, leaf));
    assert!(supertypes_resolved(db, view, healthy));

    assert!(!hierarchy_resolved(db, view, bare(db, leaf)));
    assert!(hierarchy_resolved(db, view, bare(db, healthy)));

    // Non-applied types and empty / nested intersections.
    assert!(!hierarchy_resolved(
        db,
        view,
        Type::new_primitive(db, PrimitiveType::Int)
    ));
    assert!(!hierarchy_resolved(db, view, Type::new_unit(db)));
    assert!(!hierarchy_resolved(db, view, Type::new_error(db)));
    let empty_inter = Type::new(
        db,
        TypeKind::Intersection(Box::new([])),
        Nullability::NotNull,
    );
    assert!(!hierarchy_resolved(db, view, empty_inter));
    let nested_ok = Type::new(
        db,
        TypeKind::Intersection(Box::new([
            bare(db, healthy),
            Type::new(
                db,
                TypeKind::Intersection(Box::new([bare(db, healthy)])),
                Nullability::NotNull,
            ),
        ])),
        Nullability::NotNull,
    );
    assert!(hierarchy_resolved(db, view, nested_ok));
    let nested_bad = Type::new(
        db,
        TypeKind::Intersection(Box::new([
            bare(db, healthy),
            Type::new(
                db,
                TypeKind::Intersection(Box::new([bare(db, leaf)])),
                Nullability::NotNull,
            ),
        ])),
        Nullability::NotNull,
    );
    assert!(!hierarchy_resolved(db, view, nested_bad));
    let error_origin = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("", &["Phantom"]),
    );
    assert!(!hierarchy_resolved(db, view, bare(db, error_origin)));
}

#[test]
fn comparison_hierarchy_resolved_walks_args_outer_and_rejects_error_and_infer_vars() {
    let (mut db, sf) = TestDb::single_java(
        "class Ok {}\n\
         class Broken extends Missing {}\n\
         class Box<T> {}\n\
         class WrapBroken extends Box<Broken> {}\n\
         class WrapOk extends Box<Ok> {}\n\
         class Outer<T> { class Inner {} }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let ok = resolve_type_id(db, "", "Ok").unwrap();
    let broken = resolve_type_id(db, "", "Broken").unwrap();
    let box_tid = resolve_type_id(db, "", "Box").unwrap();
    let wrap_broken = resolve_type_id(db, "", "WrapBroken").unwrap();
    let wrap_ok = resolve_type_id(db, "", "WrapOk").unwrap();
    let outer = resolve_type_id(db, "", "Outer").unwrap();
    let inner = declared_nested_type_id(db, outer, "Inner").unwrap();

    assert!(!comparison_hierarchy_resolved(
        db,
        view,
        Type::new_error(db)
    ));
    assert!(!comparison_hierarchy_resolved(
        db,
        view,
        Type::new(
            db,
            TypeKind::InferVar {
                id: InferVarId::new(0),
                flavour: InferVarFlavour::Invocation,
            },
            Nullability::NotNull,
        )
    ));
    assert!(comparison_hierarchy_resolved(
        db,
        view,
        Type::new_primitive(db, PrimitiveType::Int)
    ));
    assert!(comparison_hierarchy_resolved(db, view, bare(db, wrap_ok)));
    assert!(!comparison_hierarchy_resolved(
        db,
        view,
        bare(db, wrap_broken)
    ));
    assert!(comparison_hierarchy_resolved(
        db,
        view,
        applied(db, box_tid, vec![TypeArg::Invariant(bare(db, ok))])
    ));
    assert!(!comparison_hierarchy_resolved(
        db,
        view,
        applied(db, box_tid, vec![TypeArg::Invariant(bare(db, broken))])
    ));
    assert!(!comparison_hierarchy_resolved(
        db,
        view,
        applied(db, box_tid, vec![TypeArg::Covariant(Type::new_error(db))])
    ));
    let inner_with_broken_outer = Type::new(
        db,
        TypeKind::Applied {
            base: inner,
            args: Box::new([]),
            outer: Some(applied(
                db,
                outer,
                vec![TypeArg::Invariant(bare(db, broken))],
            )),
        },
        Nullability::NotNull,
    );
    assert!(!comparison_hierarchy_resolved(
        db,
        view,
        inner_with_broken_outer
    ));
    let inner_with_ok_outer = Type::new(
        db,
        TypeKind::Applied {
            base: inner,
            args: Box::new([]),
            outer: Some(applied(db, outer, vec![TypeArg::Invariant(bare(db, ok))])),
        },
        Nullability::NotNull,
    );
    assert!(comparison_hierarchy_resolved(db, view, inner_with_ok_outer));
}

#[test]
fn direct_supertypes_for_local_and_anonymous_classes() {
    let mut db = TestDb::new();
    let _ = db.add_java("package java.lang; public class Object {}");
    let (sf, file) = db.add_java(
        "class Base {}\n\
         interface Marker {}\n\
         class Host {\n\
             void m() {\n\
                 class LocalSub extends Base implements Marker {}\n\
                 class LocalBroken extends Missing {}\n\
                 new Base() {};\n\
                 new Marker() {};\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);
    let base = resolve_type_id(db, "", "Base").unwrap();
    let marker = resolve_type_id(db, "", "Marker").unwrap();
    let obj = resolve_type_id(db, "java.lang", "Object").unwrap();

    let (func, bwsm) = top_level_func(db, sf, |b| !b.local_classes.is_empty());
    let local_sub = find_local(db, func, &bwsm.body, "LocalSub");
    let local_broken = find_local(db, func, &bwsm.body, "LocalBroken");
    let anon_base = anonymous_class_type_id(db, func, 0);
    let anon_marker = anonymous_class_type_id(db, func, 1);

    assert_eq!(direct_supertypes(db, view, local_sub), vec![base, marker]);
    assert!(supertypes_resolved(db, view, local_sub));
    assert!(!resolve_direct_supertypes(db, view, local_broken).complete);
    assert!(!supertypes_resolved(db, view, local_broken));

    assert_eq!(direct_supertypes(db, view, anon_base), vec![base]);
    assert!(supertypes_resolved(db, view, anon_base));
    assert_eq!(direct_supertypes(db, view, anon_marker), vec![obj, marker]);
    assert!(supertypes_resolved(db, view, anon_marker));
}

#[test]
fn comparison_hierarchy_resolved_covers_arrays_functions_and_kotlin_builtins() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Ok\n\
         class Broken : Missing\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));

    let ok = bare(db, resolve_type_id_in_view(db, view, "", "Ok").unwrap());
    let broken = bare(db, resolve_type_id_in_view(db, view, "", "Broken").unwrap());
    let kt_int = bare(
        db,
        vlie_declaration_index::kotlin_builtin_type_id_in_view(db, view, "Int").unwrap(),
    );
    let kt_list = vlie_declaration_index::kotlin_builtin_type_id_in_view(db, view, "List").unwrap();

    assert!(comparison_hierarchy_resolved(db, view, kt_int));
    assert!(comparison_hierarchy_resolved(
        db,
        view,
        applied(db, kt_list, vec![TypeArg::Invariant(kt_int)])
    ));
    assert!(!comparison_hierarchy_resolved(
        db,
        view,
        applied(db, kt_list, vec![TypeArg::Invariant(broken)])
    ));
    assert!(comparison_hierarchy_resolved(
        db,
        view,
        Type::new(db, TypeKind::Array(ok), Nullability::NotNull)
    ));
    assert!(!comparison_hierarchy_resolved(
        db,
        view,
        Type::new(db, TypeKind::Array(broken), Nullability::NotNull)
    ));
    assert!(comparison_hierarchy_resolved(
        db,
        view,
        Type::new(
            db,
            TypeKind::Function {
                receiver: Some(ok),
                params: Box::new([kt_int]),
                ret: ok,
                suspend: false,
            },
            Nullability::NotNull,
        )
    ));
    assert!(!comparison_hierarchy_resolved(
        db,
        view,
        Type::new(
            db,
            TypeKind::Function {
                receiver: None,
                params: Box::new([ok]),
                ret: broken,
                suspend: false,
            },
            Nullability::NotNull,
        )
    ));
}
