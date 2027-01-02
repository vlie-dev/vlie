// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for type_arg_from_supertype_arg on function types and exhaustive primitive/compound cases.

use super::*;

#[test]
fn type_arg_from_supertype_arg_function_in_kotlin_declared_view_and_jvm_view() {
    let mut db = TestDb::new();
    let _ = db.add_java("package java.lang; public class Object {}");
    let _ = db.add_java(
        "package kotlin.jvm.functions;\n\
         public interface Function1<P1, R> {}\n\
         public interface Function2<P1, P2, R> {}\n\
         public interface Function3<P1, P2, P3, R> {}\n",
    );
    let _ = db.add_java("package kotlin.coroutines; public interface Continuation<T> {}");
    let (_, java_file) = db.add_java(
        "package p;\n\
         public class Recv {}\n\
         public class Arg {}\n\
         public class Ret {}\n",
    );
    let (_, kotlin_file) = db.add_kotlin("package p\nclass KotlinReader\n");
    db.seal_workspace();
    let db = db.db();

    let kotlin_view = ClassViewKey::of_file(db, kotlin_file);
    let jvm_view = ClassViewKey::of_file(db, java_file);
    assert_eq!(kotlin_view.source_view(), SourceView::Declared);
    assert_eq!(jvm_view.source_view(), SourceView::Jvm);

    let recv_tid = resolve_type_id(db, "p", "Recv").unwrap();
    let arg_tid = resolve_type_id(db, "p", "Arg").unwrap();
    let ret_tid = resolve_type_id(db, "p", "Ret").unwrap();
    let fn1_tid = resolve_type_id(db, "kotlin.jvm.functions", "Function1").unwrap();
    let fn2_tid = resolve_type_id(db, "kotlin.jvm.functions", "Function2").unwrap();
    let fn3_tid = resolve_type_id(db, "kotlin.jvm.functions", "Function3").unwrap();
    let cont_tid = resolve_type_id(db, "kotlin.coroutines", "Continuation").unwrap();
    let obj_tid = resolve_type_id(db, "java.lang", "Object").unwrap();

    let recv_ty = applied(db, recv_tid, Vec::new(), None, Nullability::Unknown);
    let arg_ty = applied(db, arg_tid, Vec::new(), None, Nullability::Unknown);
    let ret_ty = applied(db, ret_tid, Vec::new(), None, Nullability::Unknown);
    let obj_ty = applied(db, obj_tid, Vec::new(), None, Nullability::Unknown);

    let plain_fn = SupertypeTypeArg::Function {
        receiver: None,
        params: Arc::from([SupertypeTypeArg::Concrete(arg_tid, Arc::from([]), None)]),
        ret: Arc::new(SupertypeTypeArg::Concrete(ret_tid, Arc::from([]), None)),
        suspend: false,
    };
    let ext_fn = SupertypeTypeArg::Function {
        receiver: Some(Arc::new(SupertypeTypeArg::Concrete(
            recv_tid,
            Arc::from([]),
            None,
        ))),
        params: Arc::from([SupertypeTypeArg::Concrete(arg_tid, Arc::from([]), None)]),
        ret: Arc::new(SupertypeTypeArg::Concrete(ret_tid, Arc::from([]), None)),
        suspend: false,
    };
    let suspend_fn = SupertypeTypeArg::Function {
        receiver: None,
        params: Arc::from([SupertypeTypeArg::Concrete(arg_tid, Arc::from([]), None)]),
        ret: Arc::new(SupertypeTypeArg::Concrete(ret_tid, Arc::from([]), None)),
        suspend: true,
    };
    let suspend_ext_fn = SupertypeTypeArg::Function {
        receiver: Some(Arc::new(SupertypeTypeArg::Concrete(
            recv_tid,
            Arc::from([]),
            None,
        ))),
        params: Arc::from([SupertypeTypeArg::Concrete(arg_tid, Arc::from([]), None)]),
        ret: Arc::new(SupertypeTypeArg::Concrete(ret_tid, Arc::from([]), None)),
        suspend: true,
    };

    // Kotlin Declared view: keeps TypeKind::Function with receiver, params, ret, suspend.
    assert_eq!(
        type_arg_from_supertype_arg(db, kotlin_view, None, &[], &plain_fn),
        TypeArg::Invariant(Type::new(
            db,
            TypeKind::Function {
                receiver: None,
                params: Box::new([arg_ty]),
                ret: ret_ty,
                suspend: false,
            },
            Nullability::Unknown,
        ))
    );
    assert_eq!(
        type_arg_from_supertype_arg(db, kotlin_view, None, &[], &suspend_ext_fn),
        TypeArg::Invariant(Type::new(
            db,
            TypeKind::Function {
                receiver: Some(recv_ty),
                params: Box::new([arg_ty]),
                ret: ret_ty,
                suspend: true,
            },
            Nullability::Unknown,
        ))
    );

    // Wildcard part inside Function becomes Error; Extends part unwraps inner type.
    let fn_with_wild_and_bound = SupertypeTypeArg::Function {
        receiver: None,
        params: Arc::from([
            SupertypeTypeArg::Wildcard,
            SupertypeTypeArg::Extends(Arc::new(SupertypeTypeArg::Concrete(
                arg_tid,
                Arc::from([]),
                None,
            ))),
        ]),
        ret: Arc::new(SupertypeTypeArg::Concrete(ret_tid, Arc::from([]), None)),
        suspend: false,
    };
    assert_eq!(
        type_arg_from_supertype_arg(db, kotlin_view, None, &[], &fn_with_wild_and_bound),
        TypeArg::Invariant(Type::new(
            db,
            TypeKind::Function {
                receiver: None,
                params: Box::new([Type::new_error(db), arg_ty]),
                ret: ret_ty,
                suspend: false,
            },
            Nullability::Unknown,
        ))
    );

    // JVM view: lowers non-suspend `(Arg) -> Ret` to `Function1<in Arg, out Ret>`.
    assert_eq!(
        type_arg_from_supertype_arg(db, jvm_view, None, &[], &plain_fn),
        TypeArg::Invariant(applied(
            db,
            fn1_tid,
            vec![TypeArg::Contravariant(arg_ty), TypeArg::Covariant(ret_ty)],
            None,
            Nullability::Unknown,
        ))
    );

    // JVM view: lowers `Recv.(Arg) -> Ret` to `Function2<in Recv, in Arg, out Ret>`.
    assert_eq!(
        type_arg_from_supertype_arg(db, jvm_view, None, &[], &ext_fn),
        TypeArg::Invariant(applied(
            db,
            fn2_tid,
            vec![
                TypeArg::Contravariant(recv_ty),
                TypeArg::Contravariant(arg_ty),
                TypeArg::Covariant(ret_ty),
            ],
            None,
            Nullability::Unknown,
        ))
    );

    // JVM view: lowers `suspend (Arg) -> Ret` to
    // `Function2<in Arg, in Continuation<in Ret>, out Object>`.
    let cont_of_ret = applied(
        db,
        cont_tid,
        vec![TypeArg::Contravariant(ret_ty)],
        None,
        Nullability::Unknown,
    );
    assert_eq!(
        type_arg_from_supertype_arg(db, jvm_view, None, &[], &suspend_fn),
        TypeArg::Invariant(applied(
            db,
            fn2_tid,
            vec![
                TypeArg::Contravariant(arg_ty),
                TypeArg::Contravariant(cont_of_ret),
                TypeArg::Covariant(obj_ty),
            ],
            None,
            Nullability::Unknown,
        ))
    );

    // JVM view: lowers `suspend Recv.(Arg) -> Ret` to
    // `Function3<in Recv, in Arg, in Continuation<in Ret>, out Object>`.
    assert_eq!(
        type_arg_from_supertype_arg(db, jvm_view, None, &[], &suspend_ext_fn),
        TypeArg::Invariant(applied(
            db,
            fn3_tid,
            vec![
                TypeArg::Contravariant(recv_ty),
                TypeArg::Contravariant(arg_ty),
                TypeArg::Contravariant(cont_of_ret),
                TypeArg::Covariant(obj_ty),
            ],
            None,
            Nullability::Unknown,
        ))
    );
}

#[test]
fn type_arg_from_supertype_arg_function_jvm_view_fallbacks_when_runtime_classes_absent() {
    // When `kotlin.jvm.functions.FunctionN` is absent, JVM view falls back to `TypeKind::Function`.
    let (mut db_no_fn, sf_no_fn) = TestDb::single_java("class A {} class B {}");
    db_no_fn.seal_workspace();
    let db_no_fn = db_no_fn.db();
    let view_no_fn = ClassViewKey::of_file(db_no_fn, sf_no_fn.file_id(db_no_fn));
    let a_tid = resolve_type_id(db_no_fn, "", "A").unwrap();
    let b_tid = resolve_type_id(db_no_fn, "", "B").unwrap();
    let a_ty = applied(db_no_fn, a_tid, Vec::new(), None, Nullability::Unknown);
    let b_ty = applied(db_no_fn, b_tid, Vec::new(), None, Nullability::Unknown);
    let fn_arg = SupertypeTypeArg::Function {
        receiver: None,
        params: Arc::from([SupertypeTypeArg::Concrete(a_tid, Arc::from([]), None)]),
        ret: Arc::new(SupertypeTypeArg::Concrete(b_tid, Arc::from([]), None)),
        suspend: false,
    };
    assert_eq!(
        type_arg_from_supertype_arg(db_no_fn, view_no_fn, None, &[], &fn_arg),
        TypeArg::Invariant(Type::new(
            db_no_fn,
            TypeKind::Function {
                receiver: None,
                params: Box::new([a_ty]),
                ret: b_ty,
                suspend: false,
            },
            Nullability::Unknown,
        ))
    );

    // When `Function1` exists but `Continuation` and `Object` are absent, suspend args degrade to Error.
    let mut db_no_cont = TestDb::new();
    let _ =
        db_no_cont.add_java("package kotlin.jvm.functions; public interface Function1<P1, R> {}");
    let (_, jf) = db_no_cont.add_java("class R {}");
    db_no_cont.seal_workspace();
    let db_no_cont = db_no_cont.db();
    let view_no_cont = ClassViewKey::of_file(db_no_cont, jf);
    let r_tid = resolve_type_id(db_no_cont, "", "R").unwrap();
    let fn1_tid = resolve_type_id(db_no_cont, "kotlin.jvm.functions", "Function1").unwrap();
    let suspend_0 = SupertypeTypeArg::Function {
        receiver: None,
        params: Arc::from([]),
        ret: Arc::new(SupertypeTypeArg::Concrete(r_tid, Arc::from([]), None)),
        suspend: true,
    };
    assert_eq!(
        type_arg_from_supertype_arg(db_no_cont, view_no_cont, None, &[], &suspend_0),
        TypeArg::Invariant(applied(
            db_no_cont,
            fn1_tid,
            vec![
                TypeArg::Contravariant(Type::new_error(db_no_cont)),
                TypeArg::Covariant(Type::new_error(db_no_cont)),
            ],
            None,
            Nullability::Unknown,
        ))
    );
}

#[test]
fn type_arg_from_supertype_arg_all_primitives_in_arrays_nested_wildcards_and_stated_compound() {
    let (mut db, sf) = TestDb::single_java("class Item {}");
    db.seal_workspace();
    let db = db.db();
    let java_view = ClassViewKey::of_file(db, sf.file_id(db));
    let item_tid = resolve_type_id(db, "", "Item").unwrap();
    let item_unk = applied(db, item_tid, Vec::new(), None, Nullability::Unknown);

    // Every primitive inside Array(Primitive(p)) in Java view.
    let prim_cases = [
        (
            ItemPrimitiveType::Boolean,
            Type::new_primitive(db, PrimitiveType::Boolean),
        ),
        (
            ItemPrimitiveType::Byte,
            Type::new_primitive(db, PrimitiveType::Byte),
        ),
        (
            ItemPrimitiveType::Short,
            Type::new_primitive(db, PrimitiveType::Short),
        ),
        (
            ItemPrimitiveType::Int,
            Type::new_primitive(db, PrimitiveType::Int),
        ),
        (
            ItemPrimitiveType::Long,
            Type::new_primitive(db, PrimitiveType::Long),
        ),
        (
            ItemPrimitiveType::Float,
            Type::new_primitive(db, PrimitiveType::Float),
        ),
        (
            ItemPrimitiveType::Double,
            Type::new_primitive(db, PrimitiveType::Double),
        ),
        (
            ItemPrimitiveType::Char,
            Type::new_primitive(db, PrimitiveType::Char),
        ),
        (ItemPrimitiveType::Void, Type::new_unit(db)),
    ];
    for (item_p, expected_elem) in prim_cases {
        let arr = SupertypeTypeArg::Array(Arc::new(SupertypeTypeArg::Primitive(item_p)));
        assert_eq!(
            type_arg_from_supertype_arg(db, java_view, None, &[], &arr),
            TypeArg::Invariant(Type::new(
                db,
                TypeKind::Array(expected_elem),
                Nullability::Unknown,
            )),
            "{item_p:?}"
        );
    }

    // 2D arrays: concrete, unresolved -> Error, wildcard -> Star.
    let arr_2d = SupertypeTypeArg::Array(Arc::new(SupertypeTypeArg::Array(Arc::new(
        SupertypeTypeArg::Concrete(item_tid, Arc::from([]), None),
    ))));
    assert_eq!(
        type_arg_from_supertype_arg(db, java_view, None, &[], &arr_2d),
        TypeArg::Invariant(Type::new(
            db,
            TypeKind::Array(Type::new(
                db,
                TypeKind::Array(item_unk),
                Nullability::Unknown,
            )),
            Nullability::Unknown,
        ))
    );
    let err_2d = SupertypeTypeArg::Array(Arc::new(SupertypeTypeArg::Array(Arc::new(
        SupertypeTypeArg::Unresolved,
    ))));
    assert_eq!(
        type_arg_from_supertype_arg(db, java_view, None, &[], &err_2d),
        TypeArg::Invariant(Type::new_error(db))
    );
    let wild_2d = SupertypeTypeArg::Array(Arc::new(SupertypeTypeArg::Array(Arc::new(
        SupertypeTypeArg::Wildcard,
    ))));
    assert_eq!(
        type_arg_from_supertype_arg(db, java_view, None, &[], &wild_2d),
        TypeArg::Star
    );

    // Nested wildcards: Extends(Extends(X)), Super(Super(X)), Extends(Super(X)), Super(Extends(X)) -> Star.
    let item_c = Arc::new(SupertypeTypeArg::Concrete(item_tid, Arc::from([]), None));
    for nested_wild in [
        SupertypeTypeArg::Extends(Arc::new(SupertypeTypeArg::Extends(item_c.clone()))),
        SupertypeTypeArg::Super(Arc::new(SupertypeTypeArg::Super(item_c.clone()))),
        SupertypeTypeArg::Extends(Arc::new(SupertypeTypeArg::Super(item_c.clone()))),
        SupertypeTypeArg::Super(Arc::new(SupertypeTypeArg::Extends(item_c.clone()))),
    ] {
        assert_eq!(
            type_arg_from_supertype_arg(db, ClassViewKey::POOL, None, &[], &nested_wild),
            TypeArg::Star,
            "{nested_wild:?}"
        );
    }

    // Stated wrapping Array, Function, and Wildcard.
    let stated_arr = SupertypeTypeArg::Stated {
        nullable: true,
        ty: Arc::new(SupertypeTypeArg::Array(item_c.clone())),
    };
    assert_eq!(
        type_arg_from_supertype_arg(db, java_view, None, &[], &stated_arr),
        TypeArg::Invariant(Type::new(
            db,
            TypeKind::Array(item_unk),
            Nullability::Nullable,
        ))
    );
    let stated_fn = SupertypeTypeArg::Stated {
        nullable: false,
        ty: Arc::new(SupertypeTypeArg::Function {
            receiver: None,
            params: Arc::from([]),
            ret: item_c,
            suspend: false,
        }),
    };
    assert_eq!(
        type_arg_from_supertype_arg(db, ClassViewKey::POOL, None, &[], &stated_fn),
        TypeArg::Invariant(Type::new(
            db,
            TypeKind::Function {
                receiver: None,
                params: Box::new([]),
                ret: item_unk,
                suspend: false,
            },
            Nullability::NotNull,
        ))
    );
    let stated_wild = SupertypeTypeArg::Stated {
        nullable: true,
        ty: Arc::new(SupertypeTypeArg::Wildcard),
    };
    assert_eq!(
        type_arg_from_supertype_arg(db, ClassViewKey::POOL, None, &[], &stated_wild),
        TypeArg::Star
    );
}
