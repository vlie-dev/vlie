// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for declared bounds as written, local/inner methods, and bytecode bounds.

use super::*;

#[test]
fn java_source_bounds_preserve_resolved_nullability() {
    let mut fixture = TestDb::new();
    fixture.add_java("package androidx.annotation; public @interface Nullable {}");
    let (source, file) = fixture.add_java(
        "package p; import androidx.annotation.Nullable; \
             class C<T extends @Nullable Base, U extends Box<@Nullable Base>> { \
                 <V extends @Nullable Base, W extends Box<@Nullable Base>> void f() {} \
             } class Base {} class Box<X> {}",
    );
    let (_, reader) = fixture.add_kotlin("package p; fun read() {} ");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, reader);
    let class = TypeId::new(
        db,
        DeclOrigin::Source(file),
        FqName::from_segments("p", &["C"]),
    );
    let method = FunctionLoc::of_member(db, source.file_id(db), ItemLoc::top_level(0), 0);
    let (params, method_owner) = function_type_params(db, method).expect("method type params");
    assert!(matches!(
        params[0].bounds[0].unannotated(),
        TypeRef::Named {
            nullable: Nullability::Nullable,
            ..
        }
    ));
    for owner in [class, method_owner] {
        let direct = declared_bounds_as_written(db, view, owner, 0).expect("direct bound")[0];
        assert_eq!(direct.nullability(db), Nullability::Nullable);
        let variable = Type::new(
            db,
            TypeKind::TypeParam { owner, index: 0 },
            Nullability::NotNull,
        );
        assert!(vlie_type_hierarchy::kotlin_nullability::holds_null(
            db, view, variable
        ));
        let parameterized =
            declared_bounds_as_written(db, view, owner, 1).expect("parameterized bound")[0];
        let TypeKind::Applied { args, .. } = parameterized.kind(db) else {
            panic!("expected a parameterized bound");
        };
        assert_eq!(
            args[0].inner().expect("inner arg").nullability(db),
            Nullability::Nullable
        );
    }
}

#[test]
fn declared_bounds_missing_method_returns_none_and_detects_cycles() {
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_java(
        "package p; class C<A extends B, B extends A, D extends E, E extends Number> { \
             <T extends A & D> void f() {} }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, file);
    let class = TypeId::new(
        db,
        DeclOrigin::Source(file),
        FqName::from_segments("p", &["C"]),
    );
    assert!(bound_is_cyclic(db, view, class, 0));
    assert!(bound_is_cyclic(db, view, class, 1));
    assert!(!bound_is_cyclic(db, view, class, 2));
    let missing_method = TypeId::new(
        db,
        DeclOrigin::MethodTypeParams {
            file,
            top_level: 0,
            nesting: Box::new([]),
            member_index: 99,
        },
        FqName::from_segments("p", &["C", "missing"]),
    );
    assert!(declared_bounds_as_written(db, view, missing_method, 0).is_none());
}

#[test]
fn doubly_nested_class_bound_resolves_grandparent_type_param() {
    let mut fixture = TestDb::new();
    let (_, file) =
        fixture.add_java("package p; class A<T> { class B { class C<U extends T> {} } }");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, file);
    let a_tid = TypeId::new(
        db,
        DeclOrigin::Source(file),
        FqName::from_segments("p", &["A"]),
    );
    let c_tid = TypeId::new(
        db,
        DeclOrigin::Source(file),
        FqName::from_segments("p", &["A", "B", "C"]),
    );
    let bounds = declared_bounds_as_written(db, view, c_tid, 0).expect("U bounds");
    assert_eq!(bounds.len(), 1);
    assert!(
        matches!(
            bounds[0].kind(db),
            TypeKind::TypeParam { owner, index: 0 } if *owner == a_tid
        ),
        "expected U's bound to resolve to A's T, got {:?}",
        bounds[0].kind(db)
    );
}

#[test]
fn java_type_param_as_additional_intersection_bound_is_erroneous() {
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public interface Runnable { void run(); }");
    let (_, file) = fixture.add_java("package p; class C<T, U extends Runnable & T> {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, file);
    let c_tid = TypeId::new(
        db,
        DeclOrigin::Source(file),
        FqName::from_segments("p", &["C"]),
    );
    let bounds = declared_bounds_as_written(db, view, c_tid, 1).expect("U bounds");
    assert!(
        bound_is_erroneous(db, view, c_tid, &bounds),
        "JLS 4.4 forbids a type parameter as an additional bound after &: {:?}",
        bounds
    );
}

#[test]
fn declared_bounds_as_written_for_class_method_and_constructor() {
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_java(
        "package p;
         interface Iface {}
         class Base {}
         class Box<X> {}
         class Host<T extends Base & Iface, S extends T, Unbounded> {
             int field;
             <C extends Box<T>> Host(C c) {}
             <M extends Box<T>, N extends M> void method(M m, N n) {}
         }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, file);
    let host = resolve_type_id_in_view(db, view, "p", "Host").expect("Host");
    let base = resolve_type_id_in_view(db, view, "p", "Base").expect("Base");
    let iface = resolve_type_id_in_view(db, view, "p", "Iface").expect("Iface");
    let box_id = resolve_type_id_in_view(db, view, "p", "Box").expect("Box");

    // Class intersection bound stays a single intersection as written.
    let t_bounds = declared_bounds_as_written(db, view, host, 0).expect("T bounds");
    assert_eq!(t_bounds.len(), 1);
    let TypeKind::Intersection(parts) = t_bounds[0].kind(db) else {
        panic!(
            "expected intersection bound, got {:?}",
            t_bounds[0].kind(db)
        );
    };
    assert_eq!(parts.len(), 2);
    assert!(matches!(parts[0].kind(db), TypeKind::Applied { base: b, .. } if *b == base));
    assert!(matches!(parts[1].kind(db), TypeKind::Applied { base: b, .. } if *b == iface));

    // Sibling type-variable bound stays a TypeParam.
    let s_bounds = declared_bounds_as_written(db, view, host, 1).expect("S bounds");
    assert_eq!(s_bounds.len(), 1);
    assert!(matches!(
        s_bounds[0].kind(db),
        TypeKind::TypeParam { owner, index: 0 } if *owner == host
    ));

    // Unbounded type param returns Some(empty), out-of-bounds returns None.
    assert!(
        declared_bounds_as_written(db, view, host, 2)
            .expect("Unbounded")
            .is_empty()
    );
    assert!(declared_bounds_as_written(db, view, host, 3).is_none());

    // Non-existent class FQN in source file returns None.
    let missing_cls = TypeId::new(
        db,
        DeclOrigin::Source(file),
        FqName::from_segments("p", &["Ghost"]),
    );
    assert!(declared_bounds_as_written(db, view, missing_cls, 0).is_none());

    // Constructor type parameter referencing enclosing class's T.
    let ctor_loc = FunctionLoc::of_member(db, file, ItemLoc::top_level(3), 1);
    let (_, ctor_owner) = function_type_params(db, ctor_loc).expect("ctor type params");
    let ctor_bounds = declared_bounds_as_written(db, view, ctor_owner, 0).expect("C bounds");
    assert_eq!(ctor_bounds.len(), 1);
    let TypeKind::Applied {
        base: ctor_base,
        args: ctor_args,
        ..
    } = ctor_bounds[0].kind(db)
    else {
        panic!("expected Applied Box<T>");
    };
    assert_eq!(*ctor_base, box_id);
    assert!(matches!(
        ctor_args[0].inner().expect("T arg").kind(db),
        TypeKind::TypeParam { owner, index: 0 } if *owner == host
    ));
    assert!(declared_bounds_as_written(db, view, ctor_owner, 1).is_none());

    // Method type parameters referencing enclosing class's T and own sibling M.
    let method_loc = FunctionLoc::of_member(db, file, ItemLoc::top_level(3), 2);
    let (_, method_owner) = function_type_params(db, method_loc).expect("method type params");
    let m_bounds = declared_bounds_as_written(db, view, method_owner, 0).expect("M bounds");
    assert!(matches!(
        m_bounds[0].kind(db),
        TypeKind::Applied { base: b, .. } if *b == box_id
    ));
    let n_bounds = declared_bounds_as_written(db, view, method_owner, 1).expect("N bounds");
    assert!(matches!(
        n_bounds[0].kind(db),
        TypeKind::TypeParam { owner, index: 0 } if *owner == method_owner
    ));

    // Field member index has no type parameters -> returns None.
    let field_owner = TypeId::new(
        db,
        DeclOrigin::MethodTypeParams {
            file,
            top_level: 3,
            nesting: Box::new([]),
            member_index: 0,
        },
        FqName::from_segments("<method-type-param>", &["field"]),
    );
    assert!(declared_bounds_as_written(db, view, field_owner, 0).is_none());
}

#[test]
fn declared_bounds_as_written_for_kotlin_top_level_and_function_type_bounds() {
    let mut fixture = TestDb::new();
    let (_, kt_file) = fixture.add_kotlin(
        "package k
         open class Base
         interface Tag
         class Box<X>
         fun <T : Base, U : Box<T>> topFn(t: T, u: U) {}
         val <T : Base> T.topProp: Int get() = 0
         class Holder {
             val <T : Base> T.memberProp: Int get() = 0
         }
         class Multi<T> where T : Base, T : Tag
         class FnBound<F : (Int) -> String>
         class SuspendFnBound<S : suspend (Int) -> String>",
    );
    let (_, java_reader) = fixture.add_java("package k; class Reader {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let kt_view = ClassViewKey::of_file(db, kt_file);
    let java_view = ClassViewKey::of_file(db, java_reader);
    let base = resolve_type_id_in_view(db, kt_view, "k", "Base").expect("Base");
    let tag = resolve_type_id_in_view(db, kt_view, "k", "Tag").expect("Tag");
    let box_id = resolve_type_id_in_view(db, kt_view, "k", "Box").expect("Box");

    // Top-level Kotlin function (top-level item 3).
    let top_fn = FunctionLoc::of_member(db, kt_file, ItemLoc::top_level(3), 0);
    let (fn_params, fn_owner) = function_type_params(db, top_fn).expect("topFn params");
    assert_eq!(fn_params.len(), 2);
    let t_bounds = declared_bounds_as_written(db, kt_view, fn_owner, 0).expect("T bounds");
    assert!(matches!(t_bounds[0].kind(db), TypeKind::Applied { base: b, .. } if *b == base));
    let u_bounds = declared_bounds_as_written(db, kt_view, fn_owner, 1).expect("U bounds");
    let TypeKind::Applied { base: ub, args, .. } = u_bounds[0].kind(db) else {
        panic!("expected Box<T>");
    };
    assert_eq!(*ub, box_id);
    assert!(matches!(
        args[0].inner().expect("arg").kind(db),
        TypeKind::TypeParam { owner, index: 0 } if *owner == fn_owner
    ));

    // Top-level Kotlin property (top-level item 4).
    let top_prop = FunctionLoc::of_member(db, kt_file, ItemLoc::top_level(4), 0);
    let (prop_params, prop_owner) = function_type_params(db, top_prop).expect("topProp params");
    assert_eq!(prop_params.len(), 1);
    let prop_bounds = declared_bounds_as_written(db, kt_view, prop_owner, 0).expect("prop bounds");
    assert!(matches!(prop_bounds[0].kind(db), TypeKind::Applied { base: b, .. } if *b == base));

    // Member Kotlin property on class Holder (top-level item 5, member 0).
    let mem_prop = FunctionLoc::of_member(db, kt_file, ItemLoc::top_level(5), 0);
    let (_, mem_prop_owner) = function_type_params(db, mem_prop).expect("memberProp params");
    let mem_bounds =
        declared_bounds_as_written(db, kt_view, mem_prop_owner, 0).expect("memberProp bounds");
    assert!(matches!(mem_bounds[0].kind(db), TypeKind::Applied { base: b, .. } if *b == base));

    // Multi-bound `where` clause produces two separate bounds.
    let multi = resolve_type_id_in_view(db, kt_view, "k", "Multi").expect("Multi");
    let multi_bounds = declared_bounds_as_written(db, kt_view, multi, 0).expect("Multi bounds");
    assert_eq!(multi_bounds.len(), 2);
    assert!(matches!(multi_bounds[0].kind(db), TypeKind::Applied { base: b, .. } if *b == base));
    assert!(matches!(multi_bounds[1].kind(db), TypeKind::Applied { base: b, .. } if *b == tag));

    // Kotlin function-type bound stays TypeKind::Function as written, and
    // declared_bound_types lowers it to Function1 in Kotlin view but omits it in Java view.
    let fn_bound = resolve_type_id_in_view(db, kt_view, "k", "FnBound").expect("FnBound");
    let fn_written = declared_bounds_as_written(db, kt_view, fn_bound, 0).expect("F written");
    assert_eq!(fn_written.len(), 1);
    assert!(matches!(
        fn_written[0].kind(db),
        TypeKind::Function { suspend: false, .. }
    ));

    let fn_applied_kt = declared_bound_types(db, kt_view, fn_bound, 0).expect("F applied kt");
    assert_eq!(fn_applied_kt.len(), 1);
    let TypeKind::Applied {
        base: fn1_base,
        args: fn1_args,
        ..
    } = fn_applied_kt[0].kind(db)
    else {
        panic!(
            "expected Function1 applied type, got {:?}",
            fn_applied_kt[0].kind(db)
        );
    };
    assert_eq!(fn1_base.fqn(db).display(), "kotlin.Function1");
    assert_eq!(fn1_args.len(), 2);

    let fn_applied_java = declared_bound_types(db, java_view, fn_bound, 0).expect("F applied java");
    assert!(fn_applied_java.is_empty());

    // Suspend function-type bound lowers to kotlin.coroutines.SuspendFunction1 in Kotlin view.
    let susp_bound =
        resolve_type_id_in_view(db, kt_view, "k", "SuspendFnBound").expect("SuspendFnBound");
    let susp_applied = declared_bound_types(db, kt_view, susp_bound, 0).expect("S applied");
    assert_eq!(susp_applied.len(), 1);
    assert!(matches!(
        susp_applied[0].kind(db),
        TypeKind::Applied { base, .. } if base.fqn(db).display() == "kotlin.coroutines.SuspendFunction1"
    ));
}

#[test]
fn declared_bounds_for_local_class_and_inner_methods_of_local_and_anonymous_classes() {
    let mut fixture = TestDb::new();
    fixture.add_java("package p; class Bar {}");
    let (_, file) = fixture.add_java(
        "package p;
         interface Tag {}
         class Base {}
         class Box<X> {}
         class Outer<E> {
             static class Bar {}
             void run() {
                 class Local<N extends Base & Tag, U extends E, S extends N> {
                     <C extends Base> Local(C c) {}
                     <M extends Box<Bar>, K extends M> M copy(M m, K k) { return m; }
                 }
                 Object anon = new Object() {
                     <T extends Bar, V extends T> T id(T t, V v) { return t; }
                 };
             }
         }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, file);
    let outer = resolve_type_id_in_view(db, view, "p", "Outer").expect("Outer");
    let outer_bar = TypeId::new(
        db,
        DeclOrigin::Source(file),
        FqName::from_segments("p", &["Outer", "Bar"]),
    );
    let base = resolve_type_id_in_view(db, view, "p", "Base").expect("Base");
    let tag = resolve_type_id_in_view(db, view, "p", "Tag").expect("Tag");
    let box_id = resolve_type_id_in_view(db, view, "p", "Box").expect("Box");

    // Outer is top-level item 3; `run` is member 1 (after nested `Bar` at member 0).
    let run_fn = FunctionLoc::of_member(db, file, ItemLoc::top_level(3), 1);
    let bwsm = function_body(db, run_fn);
    let local = local_class_type_id(db, &bwsm.body, run_fn, 0).expect("Local");
    let anon = anonymous_class_type_id(db, run_fn, 0);

    // Local class own intersection bound, enclosing class type param, sibling bound.
    let local_n = declared_bounds_as_written(db, view, local, 0).expect("Local N");
    assert!(matches!(local_n[0].kind(db), TypeKind::Intersection(parts) if parts.len() == 2));
    let local_n_applied = declared_bound_types(db, view, local, 0).expect("Local N applied");
    assert_eq!(local_n_applied.len(), 2);
    assert!(matches!(local_n_applied[0].kind(db), TypeKind::Applied { base: b, .. } if *b == base));
    assert!(matches!(local_n_applied[1].kind(db), TypeKind::Applied { base: b, .. } if *b == tag));

    let local_u = declared_bounds_as_written(db, view, local, 1).expect("Local U");
    assert!(matches!(
        local_u[0].kind(db),
        TypeKind::TypeParam { owner, index: 0 } if *owner == outer
    ));

    let local_s = declared_bounds_as_written(db, view, local, 2).expect("Local S");
    assert!(matches!(
        local_s[0].kind(db),
        TypeKind::TypeParam { owner, index: 0 } if *owner == local
    ));
    assert!(declared_bounds_as_written(db, view, local, 3).is_none());

    // Local class constructor type param (inner method index 0).
    let local_ctor_fn = run_fn.child(
        db,
        InnerStep {
            class: InnerClass::Local(0),
            member: InnerMember::Method(0),
        },
    );
    let (_, local_ctor_owner) = function_type_params(db, local_ctor_fn).expect("local ctor params");
    let ctor_bounds =
        declared_bounds_as_written(db, view, local_ctor_owner, 0).expect("local ctor C");
    assert!(matches!(ctor_bounds[0].kind(db), TypeKind::Applied { base: b, .. } if *b == base));

    // Local class method type param (inner method index 1): Box<Outer.Bar> and sibling K extends M.
    let local_method_fn = run_fn.child(
        db,
        InnerStep {
            class: InnerClass::Local(0),
            member: InnerMember::Method(1),
        },
    );
    let (_, local_method_owner) =
        function_type_params(db, local_method_fn).expect("local method params");
    let lm_bounds =
        declared_bounds_as_written(db, view, local_method_owner, 0).expect("local method M");
    let TypeKind::Applied {
        base: lm_base,
        args: lm_args,
        ..
    } = lm_bounds[0].kind(db)
    else {
        panic!("expected Box<Outer.Bar>");
    };
    assert_eq!(*lm_base, box_id);
    assert!(matches!(
        lm_args[0].inner().expect("Bar arg").kind(db),
        TypeKind::Applied { base: b, .. } if *b == outer_bar
    ));
    let lk_bounds =
        declared_bounds_as_written(db, view, local_method_owner, 1).expect("local method K");
    assert!(matches!(
        lk_bounds[0].kind(db),
        TypeKind::TypeParam { owner, index: 0 } if *owner == local_method_owner
    ));

    // Anonymous class method type param: enclosing Outer.Bar shadows package p.Bar!
    let anon_method_fn = run_fn.child(
        db,
        InnerStep {
            class: InnerClass::Anonymous(0),
            member: InnerMember::Method(0),
        },
    );
    let (_, anon_method_owner) =
        function_type_params(db, anon_method_fn).expect("anon method params");
    let anon_t = declared_bounds_as_written(db, view, anon_method_owner, 0).expect("anon T");
    assert!(
        matches!(anon_t[0].kind(db), TypeKind::Applied { base: b, .. } if *b == outer_bar),
        "expected Outer.Bar to shadow package p.Bar, got {:?}",
        anon_t[0].kind(db)
    );
    let anon_v = declared_bounds_as_written(db, view, anon_method_owner, 1).expect("anon V");
    assert!(matches!(
        anon_v[0].kind(db),
        TypeKind::TypeParam { owner, index: 0 } if *owner == anon_method_owner
    ));
    assert!(declared_bounds_as_written(db, view, anon_method_owner, 2).is_none());

    // Anonymous class itself declares no type parameters -> returns None.
    assert!(declared_bounds_as_written(db, view, anon, 0).is_none());
}

#[test]
fn declared_bounds_for_bytecode_class_and_bytecode_method_type_params() {
    let mut fixture = TestDb::new();
    install_declared_bounds_classpath(&mut fixture);
    let (_, java_file) = fixture.add_java("package p; class C {}");
    let (_, kt_file) = fixture.add_kotlin("package p; class K");
    fixture.seal_workspace();
    let db = fixture.db();
    let java_view = ClassViewKey::of_file(db, java_file);
    let kt_view = ClassViewKey::of_file(db, kt_file);

    // Bytecode class: java.lang.Enum<E extends Enum<E>>
    let enum_id = resolve_type_id_in_view(db, java_view, "java.lang", "Enum").expect("Enum");
    let enum_bounds = declared_bounds_as_written(db, java_view, enum_id, 0).expect("Enum E");
    assert_eq!(enum_bounds.len(), 1);
    let TypeKind::Applied { base, args, .. } = enum_bounds[0].kind(db) else {
        panic!("expected Enum<E>, got {:?}", enum_bounds[0].kind(db));
    };
    assert_eq!(*base, enum_id);
    assert!(matches!(
        args[0].inner().expect("E arg").kind(db),
        TypeKind::TypeParam { owner, index: 0 } if *owner == enum_id
    ));
    assert!(declared_bounds_as_written(db, java_view, enum_id, 1).is_none());

    // type_param_bound_classes for bytecode class returns bare [Enum].
    let enum_classes = type_param_bound_classes(db, java_view, enum_id, 0);
    assert_eq!(enum_classes.as_ref(), &[enum_id]);

    // Bytecode method: java.util.Collections.max(<T extends Object & Comparable<? super T>>)
    let collections_id =
        resolve_type_id_in_view(db, java_view, "java.util", "Collections").expect("Collections");
    let comparable_id =
        resolve_type_id_in_view(db, java_view, "java.lang", "Comparable").expect("Comparable");
    let collections_decl = type_decl_in(db, java_view, collections_id);
    let max_member = collections_decl
        .members(db)
        .iter()
        .find(|m| {
            m.name.as_str() == "max"
                && collections_decl.member_param_count(db, m.member_index) == Some(1)
        })
        .expect("Collections.max(Collection)")
        .member_index;
    let max_owner =
        method_type_param_owner(db, java_file, collections_id, max_member).expect("max owner");
    assert!(matches!(
        max_owner.origin(db),
        DeclOrigin::BytecodeMethodTypeParams { .. }
    ));

    let max_bounds = declared_bounds_as_written(db, java_view, max_owner, 0).expect("max T");
    let max_applied = declared_bound_types(db, java_view, max_owner, 0).expect("max applied");
    assert!(!max_bounds.is_empty());
    assert!(max_applied.iter().any(|ty| matches!(
        ty.kind(db),
        TypeKind::Applied { base, args, .. } if *base == comparable_id && args.len() == 1
    )));
    assert!(declared_bounds_as_written(db, java_view, max_owner, 1).is_none());

    let max_classes = type_param_bound_classes(db, java_view, max_owner, 0);
    assert!(max_classes.contains(&comparable_id));

    // Bytecode method referencing its declaring class's type parameter:
    // java.util.Optional<T>.<X extends Throwable> orElseThrow(Supplier<? extends X>)
    let optional_id =
        resolve_type_id_in_view(db, java_view, "java.util", "Optional").expect("Optional");
    let throwable_id =
        resolve_type_id_in_view(db, java_view, "java.lang", "Throwable").expect("Throwable");
    let optional_decl = type_decl_in(db, java_view, optional_id);
    let or_else_throw = optional_decl
        .members(db)
        .iter()
        .find(|m| {
            m.name.as_str() == "orElseThrow"
                && optional_decl.member_param_count(db, m.member_index) == Some(1)
        })
        .expect("Optional.orElseThrow(Supplier)")
        .member_index;
    let oet_owner =
        method_type_param_owner(db, java_file, optional_id, or_else_throw).expect("oet owner");
    let oet_bounds = declared_bounds_as_written(db, java_view, oet_owner, 0).expect("X bounds");
    assert_eq!(oet_bounds.len(), 1);
    assert!(matches!(
        oet_bounds[0].kind(db),
        TypeKind::Applied { base, .. } if *base == throwable_id
    ));

    // Canonicalization in Kotlin view maps java.lang.Throwable -> kotlin.Throwable.
    let oet_bounds_kt = declared_bounds_as_written(db, kt_view, oet_owner, 0).expect("X bounds kt");
    assert_eq!(oet_bounds_kt.len(), 1);
    assert!(matches!(
        oet_bounds_kt[0].kind(db),
        TypeKind::Applied { base, .. } if base.fqn(db).display() == "kotlin.Throwable"
    ));
}

#[test]
fn declared_bounds_returns_none_for_error_and_schema_origins() {
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_java("package p; class C {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, file);

    let err_owner = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("p", &["Missing"]),
    );
    assert!(declared_bounds_as_written(db, view, err_owner, 0).is_none());
    assert!(declared_bound_types(db, view, err_owner, 0).is_none());
    assert!(leftmost_declared_bound(db, view, err_owner, 0).is_none());
    assert!(type_parameter_upper_bounds(db, view, err_owner, 0).is_empty());

    let schema_owner = TypeId::new(
        db,
        DeclOrigin::Schema {
            location: SchemaLocation {
                file,
                top_level: Some(0),
                nesting: Box::new([]),
                owner: BodyOwner::Member(0),
                inner: Box::new([]),
                call: 0,
            },
            columns: Arc::from([SmolStr::new_inline("id")]),
        },
        FqName::from_segments("schema", &["Row"]),
    );
    assert!(declared_bounds_as_written(db, view, schema_owner, 0).is_none());
    assert!(declared_bound_types(db, view, schema_owner, 0).is_none());
    assert!(leftmost_declared_bound(db, view, schema_owner, 0).is_none());
    assert!(type_parameter_upper_bounds(db, view, schema_owner, 0).is_empty());
}
