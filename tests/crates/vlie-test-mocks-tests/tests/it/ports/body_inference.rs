// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#[test]
fn body_inference_port_uses_real_declared_property_body() {
    use vlie_declaration_index::ClassViewKey;
    use vlie_declaration_types::ItemLoc;
    use vlie_hir_queries::FunctionLoc;
    use vlie_inference_interface::body_inference_hooks as real;
    use vlie_test_mocks::body_inference::{MockBodyType, PROVIDER, with_body_types};
    use vlie_type_model::{PrimitiveType, Type};
    let (mut fixture, file) = vlie_test_mocks::TestDb::single_kotlin(
        "class C { val p get() = 1; val q: Int = 2; fun f() {} }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let loc = ItemLoc::top_level(0);
    let owner = vlie_declaration_index::resolve_type_id(db, "", "C").unwrap();
    let getter = FunctionLoc::accessor(db, file.file_id(db), loc.clone(), 0, false);
    assert_eq!(
        real::declared_member_function(db, view, file, &loc, 0),
        getter
    );
    assert_eq!(
        (PROVIDER.declared_member_function)(db, view, file, &loc, 0),
        getter
    );
    for index in [1, 2] {
        assert_eq!(
            (PROVIDER.declared_member_function)(db, view, file, &loc, index),
            real::declared_member_function(db, view, file, &loc, index),
            "member {index}"
        );
    }
    let written = vlie_item_tree::TypeRef::Error;
    with_body_types(
        db,
        &[(getter, MockBodyType::Primitive(PrimitiveType::Int))],
        || {
            let result = (PROVIDER.omitted_member_type)(db, view, owner, 0, &written);
            assert_eq!(
                result,
                Some((getter, Type::new_primitive(db, PrimitiveType::Int)))
            );
            assert_eq!(
                (PROVIDER.omitted_member_type)(db, view, owner, 1, &written),
                None
            );
            assert_eq!(
                (PROVIDER.omitted_member_type)(db, view, owner, 2, &written),
                None
            );
            assert_eq!(
                real::omitted_member_type(db, view, owner, 0, &written).map(|(body, _)| body),
                Some(getter)
            );
        },
    );
    assert_eq!(
        (PROVIDER.omitted_member_type)(db, view, owner, 0, &written),
        None
    );
}

#[test]
fn body_inference_port_matches_real_nominal_view_projection() {
    use vlie_declaration_index::ClassViewKey;
    use vlie_inference_interface::body_inference_hooks as real;
    use vlie_test_mocks::body_inference::PROVIDER;
    use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};
    let (mut fixture, file) = vlie_test_mocks::TestDb::single_kotlin("package kotlin\nclass Int");
    let java = fixture.add_java("class Reader {}").0;
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, java.file_id(db));
    let base = vlie_declaration_index::resolve_type_id(db, "kotlin", "Int").unwrap();
    let ty = Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let expected = Type::new_primitive(db, PrimitiveType::Int);
    assert_eq!(real::as_viewed(db, view, file, ty), expected);
    assert_eq!((PROVIDER.as_viewed)(db, view, file, ty), expected);
}

#[test]
fn body_inference_port_restores_scoped_results_and_cycle_verdict() {
    use vlie_declaration_types::ItemLoc;
    use vlie_hir_queries::FunctionLoc;
    use vlie_test_mocks::body_inference::{MockBodyType, PROVIDER, with_body_types};
    let (mut fixture, file) = vlie_test_mocks::TestDb::single_kotlin("fun f() = 1");
    fixture.seal_workspace();
    let db = fixture.db();
    let body = FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(0), 0);
    assert_eq!((PROVIDER.fn_inferred_return_type)(db, body), None);
    with_body_types(
        db,
        &[(body, MockBodyType::Error { acyclic: false })],
        || {
            assert!(!(PROVIDER.implicit_return_is_acyclic)(db, body));
            assert!(
                (PROVIDER.fn_inferred_return_type)(db, body)
                    .unwrap()
                    .has_error(db)
            );
            with_body_types(db, &[(body, MockBodyType::Unit)], || {
                assert!((PROVIDER.implicit_return_is_acyclic)(db, body));
            });
            assert!(!(PROVIDER.implicit_return_is_acyclic)(db, body));
        },
    );
    assert_eq!((PROVIDER.fn_inferred_return_type)(db, body), None);
}

#[test]
fn body_inference_port_sam_signature_matches_real_descriptor_and_absence() {
    use vlie_declaration_types::ItemLoc;
    use vlie_hir_queries::FunctionLoc;
    use vlie_inference_context::walk_query_hooks::sam_function_shape;
    use vlie_inference_receiver_lookup::convention_receiver_context::body_context;
    use vlie_test_mocks::body_inference::SAM_PROVIDER;
    use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};
    let (mut fixture, file) = vlie_test_mocks::TestDb::single_kotlin(
        "fun interface FixtureSam { fun f(x: Int): Long }\nclass Plain\nfun use() {}",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let func = FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(2), 0);
    let ctx = body_context(db, func).expect("body context");
    let nominal = |name| {
        let base = vlie_declaration_index::resolve_type_id(db, "", name).expect("class");
        Type::new(
            db,
            TypeKind::Applied {
                base,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let sam = nominal("FixtureSam");
    let expected = Some((
        None,
        vec![ctx.value_type(PrimitiveType::Int)],
        ctx.value_type(PrimitiveType::Long),
        false,
    ));
    assert_eq!(sam_function_shape(sam, &ctx), expected);
    assert_eq!((SAM_PROVIDER.sam_function_shape)(sam, &ctx), expected);
    for ty in [nominal("Plain"), Type::new_error(db)] {
        assert_eq!(sam_function_shape(ty, &ctx), None);
        assert_eq!((SAM_PROVIDER.sam_function_shape)(ty, &ctx), None);
    }
}

#[test]
fn body_inference_port_checked_callback_matches_real_exceptions_and_absence() {
    use vlie_hir_queries::Expr;
    use vlie_inference_context::walk_query_hooks::callback_thrown;
    use vlie_inference_receiver_lookup::convention_receiver_context::body_context;
    use vlie_test_mocks::body_inference::{CALLBACK_THROWN_PROVIDER, with_callback_thrown};
    use vlie_type_model::{InferTy, Nullability, Type, TypeKind};
    let mut fixture = vlie_test_mocks::TestDb::new();
    fixture.add_java("package java.lang; public class Throwable {}");
    fixture.add_java("package java.lang; public class Exception extends Throwable {}");
    let (source,_)=fixture.add_java("class A { void f(Exception e) { use(() -> { throw e; }); use(() -> {}); } void h(Exception e) { use(() -> { throw e; }); use(() -> {}); } }");
    fixture.seal_workspace();
    let db = fixture.db();
    let functions = vlie_hir_queries::file_functions(db, source);
    let func = functions[0];
    let other = body_context(db, functions[1]).unwrap();
    let other_arg = other
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Lambda { .. }).then_some(id))
        .unwrap();
    let mut ctx = body_context(db, func).unwrap();
    let exception =
        vlie_declaration_index::resolve_type_id_from(db, ctx.file, "java.lang", "Exception")
            .unwrap();
    let ty = Type::new(
        db,
        TypeKind::Applied {
            base: exception,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let mut callbacks: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::Lambda { body, .. } => Some((id, *body)),
            _ => None,
        })
        .collect();
    callbacks.sort_by_key(|(id, _)| ctx.expr_position(*id));
    let [(first, first_body), (second, second_body)] = callbacks.as_slice() else {
        panic!("two callbacks")
    };
    assert_eq!(first.into_raw(), other_arg.into_raw());
    assert_eq!(callback_thrown(&ctx, *first), None);
    let thrown = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(_, e)| match e {
            Expr::Throw(value) => Some(*value),
            _ => None,
        })
        .unwrap();
    ctx.in_progress.record_expr(thrown, InferTy::Resolved(ty));
    for body in [*first_body, *second_body] {
        ctx.in_progress
            .record_expr(body, InferTy::Resolved(Type::new_unit(db)));
    }
    let real = callback_thrown(&ctx, *first);
    assert_eq!(real, Some(vec![ty]));
    assert_eq!(callback_thrown(&ctx, *second), Some(vec![]));
    with_callback_thrown(&ctx, *first, &[exception], || {
        assert_eq!(
            (CALLBACK_THROWN_PROVIDER.callback_thrown)(&ctx, *first),
            real
        );
        assert_eq!(
            (CALLBACK_THROWN_PROVIDER.callback_thrown)(&ctx, *second),
            None
        );
        assert_eq!(
            (CALLBACK_THROWN_PROVIDER.callback_thrown)(&other, other_arg),
            None
        );
        let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            with_callback_thrown(&other, other_arg, &[], || {
                assert_eq!(
                    (CALLBACK_THROWN_PROVIDER.callback_thrown)(&other, other_arg),
                    Some(vec![])
                );
                assert_eq!(
                    (CALLBACK_THROWN_PROVIDER.callback_thrown)(&ctx, *first),
                    None
                );
                std::panic::panic_any("restore previous body script");
            });
        }));
        assert_eq!(
            unwind.unwrap_err().downcast_ref::<&str>(),
            Some(&"restore previous body script")
        );
        assert_eq!(
            (CALLBACK_THROWN_PROVIDER.callback_thrown)(&ctx, *first),
            real
        );
        assert_eq!(
            (CALLBACK_THROWN_PROVIDER.callback_thrown)(&other, other_arg),
            None
        );
        with_callback_thrown(&ctx, *second, &[], || {
            assert_eq!(
                (CALLBACK_THROWN_PROVIDER.callback_thrown)(&ctx, *second),
                callback_thrown(&ctx, *second)
            );
        });
        assert_eq!(
            (CALLBACK_THROWN_PROVIDER.callback_thrown)(&ctx, *first),
            real
        );
    });
    assert_eq!(
        (CALLBACK_THROWN_PROVIDER.callback_thrown)(&ctx, *first),
        None
    );
}
