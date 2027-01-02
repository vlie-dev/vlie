// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for body/anonymous helpers, lexical enclosing, qualified supertype clauses, wildcard refinement, and local records/enums.

use super::*;

#[test]
fn body_and_anonymous_superclass_interface_and_diamond_helpers() {
    let mut db = TestDb::new();
    let _ = db.add_java("package java.lang; public class Object {}");
    let (sf, file) = db.add_java(
        "class Val {}\n\
         class Base<T> {}\n\
         class Pair<A, B> {}\n\
         interface Task<T> {}\n\
         class Host {\n\
             void m() {\n\
                 class LocalBox<T> extends Base<T> {}\n\
                 new Base<Val>() {};\n\
                 new Task<Val>() {};\n\
                 new Object() {};\n\
                 new Base<>() {};\n\
                 new Base() {};\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);
    let val = bare(db, resolve_type_id(db, "", "Val").unwrap());
    let base = resolve_type_id(db, "", "Base").unwrap();
    let pair = resolve_type_id(db, "", "Pair").unwrap();
    let task = resolve_type_id(db, "", "Task").unwrap();
    let obj = resolve_type_id(db, "java.lang", "Object").unwrap();
    let host = resolve_type_id(db, "", "Host").unwrap();

    let (func, bwsm) = top_level_func(db, sf, |b| !b.local_classes.is_empty());
    let local_box = find_local(db, func, &bwsm.body, "LocalBox");
    let anon_base_val = anonymous_class_type_id(db, func, 0);
    let anon_task_val = anonymous_class_type_id(db, func, 1);
    let anon_obj = anonymous_class_type_id(db, func, 2);
    let anon_diamond = anonymous_class_type_id(db, func, 3);
    let anon_raw = anonymous_class_type_id(db, func, 4);

    // body_class_superclass
    assert!(body_class_superclass(db, host, &[]).is_none());
    let local_sup =
        body_class_superclass(db, local_box, &[TypeArg::Invariant(val)]).expect("Base<Val>");
    assert!(matches!(
        local_sup.kind(db),
        TypeKind::Applied { base: b, args, .. }
            if *b == base && args.as_ref() == [TypeArg::Invariant(val.with_platform_occurrence(db))]
    ));
    let anon_sup = body_class_superclass(db, anon_base_val, &[]).expect("Base<Val>");
    assert!(matches!(
        anon_sup.kind(db),
        TypeKind::Applied { base: b, args, .. }
            if *b == base
                && args.len() == 1
                && matches!(&args[0], TypeArg::Invariant(t)
                    if matches!(t.kind(db), TypeKind::Applied { base: v, .. } if *v == resolve_type_id(db, "", "Val").unwrap()))
    ));
    let anon_task_sup = body_class_superclass(db, anon_task_val, &[]).expect("Object");
    assert!(matches!(
        anon_task_sup.kind(db),
        TypeKind::Applied { base: b, .. } if *b == obj
    ));

    // anonymous_class_superclass & anonymous_class_interface
    assert!(anonymous_class_superclass(db, host).is_none());
    assert!(anonymous_class_superclass(db, local_box).is_none());
    assert!(anonymous_class_superclass(db, anon_base_val).is_some());
    assert!(anonymous_class_superclass(db, anon_task_val).is_none());
    assert!(matches!(
        anonymous_class_superclass(db, anon_obj),
        Some(sup) if matches!(sup.kind(db), TypeKind::Applied { base, .. } if *base == obj)
    ));

    assert!(anonymous_class_interface(db, host).is_none());
    assert!(anonymous_class_interface(db, anon_base_val).is_none());
    let iface = anonymous_class_interface(db, anon_task_val).expect("Task<Val>");
    assert!(matches!(
        iface.kind(db),
        TypeKind::Applied { base: b, args, .. } if *b == task && args.len() == 1
    ));

    // is_diamond_anonymous
    assert!(is_diamond_anonymous(db, anon_diamond));
    assert!(!is_diamond_anonymous(db, anon_base_val));
    assert!(!is_diamond_anonymous(db, anon_raw));
    assert!(!is_diamond_anonymous(db, local_box));
    assert!(!is_diamond_anonymous(db, host));

    // unsettled_diamond
    let unsettled_pair = unsettled_diamond(db, view, pair, None, Nullability::Unknown);
    assert_eq!(unsettled_pair.nullability(db), Nullability::Unknown);
    assert_eq!(
        unsettled_pair.kind(db),
        &TypeKind::Applied {
            base: pair,
            args: Box::new([
                TypeArg::Invariant(Type::new_error(db)),
                TypeArg::Invariant(Type::new_error(db)),
            ]),
            outer: None,
        }
    );
    let unsettled_host = unsettled_diamond(db, view, host, None, Nullability::NotNull);
    assert_eq!(
        unsettled_host.kind(db),
        &TypeKind::Applied {
            base: host,
            args: Box::new([]),
            outer: None,
        }
    );
}

#[test]
fn anonymous_declaration_supertype_for_kotlin_anonymous_objects() {
    let (mut db, sf) = TestDb::single_kotlin(
        "open class Base\n\
         interface I1\n\
         interface I2\n\
         fun host() {\n\
             val a = object : Base() {}\n\
             val b = object : I1 {}\n\
             val c = object {}\n\
             val d = object : I1, I2 {}\n\
             val e = object : Missing {}\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let base = resolve_type_id_in_view(db, view, "", "Base").unwrap();
    let i1 = resolve_type_id_in_view(db, view, "", "I1").unwrap();

    let (func, bwsm) = top_level_func(db, sf, |b| b.anonymous_classes.len() == 5);
    assert_eq!(bwsm.body.anonymous_classes.len(), 5);
    let a = anonymous_class_type_id(db, func, 0);
    let b = anonymous_class_type_id(db, func, 1);
    let c = anonymous_class_type_id(db, func, 2);
    let d = anonymous_class_type_id(db, func, 3);
    let e = anonymous_class_type_id(db, func, 4);

    assert!(matches!(
        anonymous_declaration_supertype(db, view, a).map(|t| t.kind(db)),
        Some(TypeKind::Applied { base: sup, .. }) if *sup == base
    ));
    assert!(matches!(
        anonymous_declaration_supertype(db, view, b).map(|t| t.kind(db)),
        Some(TypeKind::Applied { base: sup, .. }) if *sup == i1
    ));
    assert!(matches!(
        anonymous_declaration_supertype(db, view, c).map(|t| t.kind(db)),
        Some(TypeKind::Applied { base: sup, .. })
            if sup.fqn(db).package == "kotlin" && sup.fqn(db).class_path.as_ref() == ["Any"]
    ));
    assert!(
        anonymous_declaration_supertype(db, view, d).is_none(),
        "multiple explicit interfaces have no single exposed supertype"
    );
    assert!(
        anonymous_declaration_supertype(db, view, e).is_none(),
        "unresolved supertype makes object incomplete"
    );
    assert!(anonymous_declaration_supertype(db, view, base).is_none());
}

// ============================================================================
// lexically_enclosing_class
// ============================================================================

#[test]
fn lexically_enclosing_class_covers_top_level_nested_local_and_anonymous_chains() {
    let (mut db, sf) = TestDb::single_java(
        "class Top {\n\
             static class StaticNested {\n\
                 class DeepInner {}\n\
             }\n\
             void m() {\n\
                 class LocalInMethod {\n\
                     class MemberOfLocal {}\n\
                     void innerMethod() {\n\
                         class LocalInLocalMethod {}\n\
                         new Object() {};\n\
                     }\n\
                 }\n\
                 new Object() {\n\
                     class MemberOfAnon {}\n\
                     void anonMethod() {\n\
                         class LocalInAnonMethod {}\n\
                     }\n\
                 };\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();

    let top = resolve_type_id(db, "", "Top").unwrap();
    let static_nested = declared_nested_type_id(db, top, "StaticNested").unwrap();
    let deep_inner = declared_nested_type_id(db, static_nested, "DeepInner").unwrap();

    assert_eq!(lexically_enclosing_class(db, top), None);
    assert_eq!(lexically_enclosing_class(db, static_nested), Some(top));
    assert_eq!(
        lexically_enclosing_class(db, deep_inner),
        Some(static_nested)
    );

    let (m_func, m_bwsm) = top_level_func(db, sf, |b| {
        b.local_classes
            .iter()
            .any(|c| c.name.as_str() == "LocalInMethod")
    });
    let local_in_method = find_local(db, m_func, &m_bwsm.body, "LocalInMethod");
    let member_of_local = find_local(db, m_func, &m_bwsm.body, "MemberOfLocal");
    let member_of_anon = find_local(db, m_func, &m_bwsm.body, "MemberOfAnon");
    let anon_in_method = anonymous_class_type_id(db, m_func, 0);

    assert_eq!(lexically_enclosing_class(db, local_in_method), Some(top));
    assert_eq!(lexically_enclosing_class(db, anon_in_method), Some(top));
    assert_eq!(
        lexically_enclosing_class(db, member_of_local),
        Some(local_in_method)
    );
    assert_eq!(
        lexically_enclosing_class(db, member_of_anon),
        Some(anon_in_method)
    );

    // Local & anonymous declared inside a method of LocalInMethod.
    let inner_method = find_inner_method(db, sf, "innerMethod");
    let inner_bwsm = function_body(db, inner_method);
    let local_in_local_method =
        find_local(db, inner_method, &inner_bwsm.body, "LocalInLocalMethod");
    let anon_in_local_method = anonymous_class_type_id(db, inner_method, 0);
    assert_eq!(
        lexically_enclosing_class(db, local_in_local_method),
        Some(local_in_method)
    );
    assert_eq!(
        lexically_enclosing_class(db, anon_in_local_method),
        Some(local_in_method)
    );

    // Local declared inside a method of anon_in_method.
    let anon_method = find_inner_method(db, sf, "anonMethod");
    let anon_bwsm = function_body(db, anon_method);
    let local_in_anon_method = find_local(db, anon_method, &anon_bwsm.body, "LocalInAnonMethod");
    assert_eq!(
        lexically_enclosing_class(db, local_in_anon_method),
        Some(anon_in_method)
    );
}

#[test]
fn lexically_enclosing_class_for_kotlin_top_level_function_local_is_none() {
    let (mut db, sf) = TestDb::single_kotlin("fun top() { class Local }");
    db.seal_workspace();
    let db = db.db();
    let (func, bwsm) = top_level_func(db, sf, |b| !b.local_classes.is_empty());
    let local = find_local(db, func, &bwsm.body, "Local");
    assert_eq!(lexically_enclosing_class(db, local), None);
}

#[test]
fn qualified_supertype_clause_preserves_parameterized_and_raw_outer_for_source_and_bytecode() {
    let mut db = TestDb::new();
    install_memory_classpath(
        db.db_mut(),
        &[
            ("lib/Elem", class_file("lib/Elem", "java/lang/Object")),
            (
                "lib/Out",
                class_file_with_signature(
                    "lib/Out",
                    "java/lang/Object",
                    "<T:Ljava/lang/Object;>Ljava/lang/Object;",
                ),
            ),
            (
                "lib/Out$Inner",
                inner_class_file("lib/Out$Inner", "lib/Out", "Inner", 0x0001),
            ),
            (
                "lib/BcSub",
                class_file_with_signature(
                    "lib/BcSub",
                    "lib/Out$Inner",
                    "Llib/Out<Llib/Elem;>.Inner;",
                ),
            ),
        ],
    );
    let (_, sf_file) = db.add_java(
        "class Val {}\n\
         class Out<T> {\n\
             class Inner {}\n\
         }\n\
         class ParamSub extends Out<Val>.Inner {\n\
             ParamSub(Out<Val> o) { o.super(); }\n\
         }\n\
         class RawSub extends Out.Inner {\n\
             RawSub(Out o) { o.super(); }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf_file);

    let val = resolve_type_id(db, "", "Val").unwrap();
    let out = resolve_type_id(db, "", "Out").unwrap();
    let inner = declared_nested_type_id(db, out, "Inner").unwrap();
    let param_sub = resolve_type_id(db, "", "ParamSub").unwrap();
    let raw_sub = resolve_type_id(db, "", "RawSub").unwrap();

    // Source `ParamSub extends Out<Val>.Inner` carries `outer = Some(Out<Val>)`.
    let param_supers = parameterized_supertypes(db, view, bare(db, param_sub));
    let param_inner = param_supers
        .iter()
        .find(|t| matches!(t.kind(db), TypeKind::Applied { base, .. } if *base == inner))
        .expect("Out<Val>.Inner");
    assert!(matches!(
        param_inner.kind(db),
        TypeKind::Applied { outer: Some(o), .. }
            if matches!(o.kind(db), TypeKind::Applied { base, args, .. }
                if *base == out
                    && args.len() == 1
                    && matches!(&args[0], TypeArg::Invariant(t)
                        if matches!(t.kind(db), TypeKind::Applied { base: v, .. } if *v == val)))
    ));

    // Source `RawSub extends Out.Inner` carries raw erased `outer = Some(Out)`.
    let raw_supers = parameterized_supertypes(db, view, bare(db, raw_sub));
    let raw_inner = raw_supers
        .iter()
        .find(|t| matches!(t.kind(db), TypeKind::Applied { base, .. } if *base == inner))
        .expect("Out.Inner");
    assert!(matches!(
        raw_inner.kind(db),
        TypeKind::Applied { outer: Some(o), .. }
            if matches!(o.kind(db), TypeKind::Applied { base, args, .. }
                if *base == out && args.is_empty())
    ));

    // Bytecode `BcSub` with signature `Llib/Out<Llib/Elem;>.Inner;` preserves `lib.Out<lib.Elem>` as outer.
    let bc_sub = classpath_type_id(db, "lib", "BcSub").unwrap();
    let bc_out = classpath_type_id(db, "lib", "Out").unwrap();
    let bc_elem = classpath_type_id(db, "lib", "Elem").unwrap();
    let bc_inner = declared_nested_type_id(db, bc_out, "Inner").unwrap();
    let bc_supers = parameterized_supertypes(db, view, bare(db, bc_sub));
    let bc_found = bc_supers
        .iter()
        .find(|t| matches!(t.kind(db), TypeKind::Applied { base, .. } if *base == bc_inner))
        .expect("lib.Out<lib.Elem>.Inner");
    assert!(matches!(
        bc_found.kind(db),
        TypeKind::Applied { outer: Some(o), .. }
            if matches!(o.kind(db), TypeKind::Applied { base, args, .. }
                if *base == bc_out
                    && args.len() == 1
                    && matches!(&args[0], TypeArg::Invariant(t)
                        if matches!(t.kind(db), TypeKind::Applied { base: e, .. } if *e == bc_elem)))
    ));
}

#[test]
fn wildcard_bound_refinement_handles_nested_applied_covariant_contravariant_array_and_f_bounds() {
    let mut db = TestDb::new();
    let _ = db.add_java("package java.lang; public class Object {}");
    let (_, file) = db.add_java(
        "class Item {}\n\
         class Box<T> {}\n\
         interface Y<T> {}\n\
         class PlainObj<T extends Object> implements Y<T> {}\n\
         class FBound<C extends FBound<C>> implements Y<C> {}\n\
         class NestedApplied<A, B extends Box<A>> implements Y<B> {}\n\
         class CovBound<A, B extends Box<? extends A>> implements Y<B> {}\n\
         class ContraBound<A, B extends Box<? super A>> implements Y<B> {}\n\
         class ArrBound<A, B extends Box<A[]>> implements Y<B> {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let item_tid = resolve_type_id(db, "", "Item").unwrap();
    let item = bare(db, item_tid);
    let box_tid = resolve_type_id(db, "", "Box").unwrap();
    let y_tid = resolve_type_id(db, "", "Y").unwrap();

    let y_arg = |class_name: &str, args| {
        let tid = resolve_type_id(db, "", class_name).unwrap();
        parameterized_supertypes(db, view, applied(db, tid, args))
            .iter()
            .find_map(|s| match s.kind(db) {
                TypeKind::Applied { base, args, .. } if *base == y_tid => args.first().cloned(),
                _ => None,
            })
            .expect("Y supertype")
    };

    // Bound `Object` is filtered out, leaving `Y<?>`.
    assert_eq!(y_arg("PlainObj", vec![TypeArg::Star]), TypeArg::Star);

    // F-bound `C extends FBound<C>` read as `FBound<?>` -> `Y<? extends FBound<?>>`.
    let fbound_tid = resolve_type_id(db, "", "FBound").unwrap();
    assert!(matches!(
        y_arg("FBound", vec![TypeArg::Star]),
        TypeArg::Covariant(t)
            if matches!(t.kind(db), TypeKind::Applied { base, args, .. }
                if *base == fbound_tid && args.as_ref() == [TypeArg::Star])
    ));

    // `NestedApplied<Item, ?>` -> `Y<? extends Box<Item>>`.
    assert!(matches!(
        y_arg("NestedApplied", vec![TypeArg::Invariant(item), TypeArg::Star]),
        TypeArg::Covariant(t)
            if matches!(t.kind(db), TypeKind::Applied { base, args, .. }
                if *base == box_tid && args.as_ref() == [TypeArg::Invariant(item)])
    ));

    // `CovBound<Item, ?>` -> `Y<? extends Box<? extends Item>>`; `CovBound<? super Item, ?>` -> `Y<? extends Box<?>>`.
    assert!(matches!(
        y_arg("CovBound", vec![TypeArg::Invariant(item), TypeArg::Star]),
        TypeArg::Covariant(t)
            if matches!(t.kind(db), TypeKind::Applied { base, args, .. }
                if *base == box_tid && args.as_ref() == [TypeArg::Covariant(item)])
    ));
    assert!(matches!(
        y_arg("CovBound", vec![TypeArg::Contravariant(item), TypeArg::Star]),
        TypeArg::Covariant(t)
            if matches!(t.kind(db), TypeKind::Applied { base, args, .. }
                if *base == box_tid && args.as_ref() == [TypeArg::Star])
    ));

    // `ContraBound<Item, ?>` -> `Y<? extends Box<? super Item>>`; `ContraBound<? extends Item, ?>` -> `Y<? extends Box<?>>`.
    assert!(matches!(
        y_arg("ContraBound", vec![TypeArg::Invariant(item), TypeArg::Star]),
        TypeArg::Covariant(t)
            if matches!(t.kind(db), TypeKind::Applied { base, args, .. }
                if *base == box_tid && args.as_ref() == [TypeArg::Contravariant(item)])
    ));
    assert!(matches!(
        y_arg("ContraBound", vec![TypeArg::Covariant(item), TypeArg::Star]),
        TypeArg::Covariant(t)
            if matches!(t.kind(db), TypeKind::Applied { base, args, .. }
                if *base == box_tid && args.as_ref() == [TypeArg::Star])
    ));

    // `ArrBound<Item, ?>` -> `Y<? extends Box<Item[]>>`; `ArrBound<?, ?>` leaves A in scope so stays `Y<?>`.
    assert!(matches!(
        y_arg("ArrBound", vec![TypeArg::Invariant(item), TypeArg::Star]),
        TypeArg::Covariant(t)
            if matches!(t.kind(db), TypeKind::Applied { base, args, .. }
                if *base == box_tid && matches!(args.first(), Some(TypeArg::Invariant(arr))
                    if matches!(arr.kind(db), TypeKind::Array(elem) if *elem == item)))
    ));
    assert_eq!(
        y_arg("ArrBound", vec![TypeArg::Star, TypeArg::Star]),
        TypeArg::Star
    );
}

#[test]
fn kotlin_view_includes_mapped_kotlin_side_for_java_types() {
    let mut db = TestDb::new();
    let _ = db.add_java(
        "package java.lang; public class Object {} public interface CharSequence {}\n\
         public final class String implements CharSequence {}",
    );
    let _ = db.add_kotlin("package kotlin\ninterface CharSequence\nclass String : CharSequence");
    let (_, kotlin_file) = db.add_kotlin("class Reader");
    db.seal_workspace();
    let db = db.db();
    let kotlin_view = ClassViewKey::of_file(db, kotlin_file);

    let j_string = resolve_type_id(db, "java.lang", "String").unwrap();
    let supers = parameterized_supertypes(db, kotlin_view, bare(db, j_string));
    assert!(
        supers.iter().any(|t| matches!(
            t.kind(db),
            TypeKind::Applied { base, .. }
                if base.fqn(db).package == "kotlin" && base.fqn(db).class_path.as_ref() == ["CharSequence"]
        )),
        "Kotlin view must include kotlin.CharSequence supertype for java.lang.String; got {supers:?}"
    );
}

#[test]
fn local_record_local_interface_and_enum_constant_body_supertypes() {
    let mut db = TestDb::new();
    let _ = db.add_java(
        "package java.lang;\n\
         public class Object {}\n\
         public abstract class Record {}\n\
         public abstract class Enum<E extends Enum<E>> {}\n",
    );
    let (sf, file) = db.add_java(
        "interface BaseIface {}\n\
         enum Op {\n\
             PLUS {\n\
                 int apply(int a, int b) { return a + b; }\n\
             };\n\
             abstract int apply(int a, int b);\n\
         }\n\
         class Host {\n\
             void m() {\n\
                 record Pair(int x, int y) {}\n\
                 interface LocalIface {}\n\
                 interface SubLocalIface extends BaseIface {}\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let obj = resolve_type_id(db, "java.lang", "Object").unwrap();
    let record_tid = resolve_type_id(db, "java.lang", "Record").unwrap();
    let base_iface = resolve_type_id(db, "", "BaseIface").unwrap();
    let op_tid = resolve_type_id(db, "", "Op").unwrap();

    let (func, bwsm) = top_level_func(db, sf, |b| {
        b.local_classes.iter().any(|c| c.name.as_str() == "Pair")
    });
    let pair = find_local(db, func, &bwsm.body, "Pair");
    let local_iface = find_local(db, func, &bwsm.body, "LocalIface");
    let sub_local_iface = find_local(db, func, &bwsm.body, "SubLocalIface");

    assert!(direct_supertypes(db, view, pair).contains(&record_tid));
    assert!(supertypes_resolved(db, view, pair));
    assert_eq!(direct_supertypes(db, view, local_iface), vec![obj]);
    assert_eq!(
        direct_supertypes(db, view, sub_local_iface),
        vec![base_iface]
    );

    // Enum constant body anonymous class has `Op` as its direct superclass.
    let (op_func, op_bwsm) = vlie_hir_queries::file_field_initializers(db, sf)
        .into_iter()
        .find_map(|f| {
            let bwsm = function_body(db, f);
            bwsm.body
                .anonymous_classes
                .iter()
                .any(|a| a.is_enum_constant_body())
                .then_some((f, bwsm))
        })
        .expect("enum constant body initializer");
    let enum_anon_idx = op_bwsm
        .body
        .anonymous_classes
        .iter()
        .position(|a| a.is_enum_constant_body())
        .unwrap() as u32;
    let enum_anon = anonymous_class_type_id(db, op_func, enum_anon_idx);
    assert_eq!(direct_supertypes(db, view, enum_anon), vec![op_tid]);
    assert!(supertypes_resolved(db, view, enum_anon));
}
