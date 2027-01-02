// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn extension_property_attribution_records_the_selected_declaration() {
    let (mut db, file) = TestDb::single_kotlin(
        "class A\nclass B\nval A.item: B get() = B()\nfun use(a:A) { a.item }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 3);
    let field = expression(
        &ctx,
        |e| matches!(e, Expr::FieldAccess { name, .. } if name == "item"),
    );
    let receiver = match &ctx.bwsm.body.exprs[field] {
        Expr::FieldAccess { receiver, .. } => *receiver,
        _ => panic!("field"),
    };
    let a = nominal(&ctx, "A");
    let b = nominal(&ctx, "B");
    ctx.in_progress.record_expr(receiver, InferTy::Resolved(a));
    assert_eq!(
        extension_property_attribution::infer_access::<InferenceWalk>(
            &mut ctx, field, receiver, a, "item"
        ),
        Some(InferTy::Resolved(b))
    );
    let (owner, index) = ctx
        .in_progress
        .field_resolutions
        .get(field)
        .and_then(|resolved| *resolved)
        .expect("property resolution");
    assert_eq!(
        ctx.type_decl(owner)
            .member(ctx.db, index)
            .expect("property member")
            .name
            .as_str(),
        "item"
    );
    assert_eq!(
        extension_property_attribution::infer_access::<InferenceWalk>(
            &mut ctx, field, receiver, b, "item"
        ),
        None
    );
}

#[test]
fn java_does_not_attribute_a_kotlin_extension_property() {
    let (mut db, file) = TestDb::single_java("class A { int f() { return this.item; } }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let field = expression(&ctx, |e| matches!(e, Expr::FieldAccess { .. }));
    let receiver = match &ctx.bwsm.body.exprs[field] {
        Expr::FieldAccess { receiver, .. } => *receiver,
        _ => panic!("field"),
    };
    let int = ctx.value_type(PrimitiveType::Int);
    assert_eq!(
        extension_property_attribution::infer_access::<InferenceWalk>(
            &mut ctx, field, receiver, int, "item"
        ),
        None
    );
    assert!(ctx.in_progress.field_resolutions.get(field).is_none());
}

#[test]
fn coverage_extension_property_class_qualifier_requires_companion() {
    let (mut db, file) = TestDb::single_kotlin(
        "class Value\nclass With { companion object {} }\nclass Without\nval With.Companion.item: Value get() = Value()\nval Without.item: Value get() = Value()\nfun use() { With.item; Without.item }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 5);
    let value = nominal(&ctx, "Value");
    for (name, expected) in [("With", Some(InferTy::Resolved(value))), ("Without", None)] {
        let at = expression(
            &ctx,
            |e| matches!(e, Expr::FieldAccess { receiver, name: field, .. } if field == "item" && matches!(&ctx.bwsm.body.exprs[*receiver], Expr::Path(path) if path.segments[0] == name)),
        );
        let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[at] else {
            panic!("field access")
        };
        let receiver_ty = nominal(&ctx, name);
        let class = super::class(&ctx, name);
        ctx.in_progress.record_type_name(receiver, class);
        ctx.in_progress
            .record_expr(receiver, InferTy::Resolved(receiver_ty));
        let actual = extension_property_attribution::infer_access::<InferenceWalk>(
            &mut ctx,
            at,
            receiver,
            receiver_ty,
            "item",
        );
        assert_eq!(actual, expected);
        assert_eq!(
            ctx.in_progress.field_resolutions.get(at).is_some(),
            expected.is_some()
        );
    }
}

#[test]
fn coverage_extension_property_receives_dispatch_for_read_and_write() {
    let (mut db, file) = TestDb::single_kotlin(
        "class Value\nclass Receiver\nclass Owner { var Receiver.item: Value get() = Value(); set(value) {}\nfun use(r: Receiver, v: Value) { r.item; r.item = v } }",
    );
    db.seal_workspace();
    let func = vlie_hir_queries::file_functions(db.db(), file)
        .into_iter()
        .find(|func| {
            vlie_hir_queries::function_body(db.db(), *func)
                .body
                .exprs
                .iter()
                .any(|(_, e)| matches!(e, Expr::FieldAccess { name, .. } if name == "item"))
        })
        .expect("function using member extension");
    let mut ctx = vlie_test_mocks::inference::context_for_function(db.db(), file, func);
    let owner = nominal(&ctx, "Owner");
    let owner_id = super::class(&ctx, "Owner");
    let receiver_ty = nominal(&ctx, "Receiver");
    let expected = InferTy::Resolved(nominal(&ctx, "Value"));
    let accesses: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::FieldAccess { receiver, name, .. } if name == "item" => Some((id, *receiver)),
            _ => None,
        })
        .collect();
    assert_eq!(accesses.len(), 2);
    assert_eq!(
        accesses
            .iter()
            .filter(|(at, _)| ctx.is_assignment_target(*at))
            .count(),
        1
    );
    for (at, receiver) in accesses {
        ctx.in_progress
            .record_expr(receiver, InferTy::Resolved(receiver_ty));
        assert_eq!(
            extension_property_attribution::infer_access::<InferenceWalk>(
                &mut ctx,
                at,
                receiver,
                receiver_ty,
                "item"
            ),
            Some(expected.clone())
        );
        assert_eq!(
            ctx.in_progress.dispatch_receiver_types.get(&at),
            Some(&owner)
        );
        let (actual_owner, index) = ctx
            .in_progress
            .field_resolutions
            .get(at)
            .and_then(|r| *r)
            .expect("member extension resolved");
        assert_eq!(actual_owner, owner_id);
        assert_eq!(
            ctx.type_decl(actual_owner)
                .member(ctx.db, index)
                .expect("extension property")
                .name
                .as_str(),
            "item"
        );
    }
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn coverage_bare_member_extension_records_dispatch_and_property_type() {
    let (mut db, file) = TestDb::single_kotlin(
        "class Value\nclass Receiver\nclass Owner { val Receiver.item: Value get() = Value()\nfun Receiver.use() = item }",
    );
    db.seal_workspace();
    let func = vlie_hir_queries::file_functions(db.db(), file)
        .into_iter()
        .find(|func| {
            vlie_hir_queries::function_body(db.db(), *func)
                .body
                .exprs
                .iter()
                .any(|(_, e)| matches!(e, Expr::Path(path) if path.segments[0] == "item"))
        })
        .expect("extension function");
    let mut ctx = vlie_test_mocks::inference::context_for_function(db.db(), file, func);
    let at = expression(
        &ctx,
        |e| matches!(e, Expr::Path(path) if path.segments[0] == "item"),
    );
    let expected = InferTy::Resolved(nominal(&ctx, "Value"));
    let dispatch = nominal(&ctx, "Owner");
    assert!(path_and_field_attribution::names_a_value_or_type::<
        InferenceWalk,
    >(&ctx, at, "item"));
    assert_eq!(
        path_and_field_attribution::infer_path::<InferenceWalk>(&mut ctx, at, &["item".into()]),
        expected
    );
    assert_eq!(
        ctx.in_progress.dispatch_receiver_types.get(&at),
        Some(&dispatch)
    );
    assert!(
        matches!(ctx.in_progress.path_resolutions.get(at), Some(vlie_name_resolution::ResolvedName::Member { owner, .. }) if *owner == super::class(&ctx, "Owner"))
    );
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn coverage_more_extension_setter_api_gate_preserves_getter_resolution() {
    use std::{collections::BTreeMap, sync::Arc};
    use vlie_salsa::{Compilation, CompilationId, FileCompilations, KotlincOptions};

    for (api, available) in [("2.0", false), ("2.1", true)] {
        let (mut db, file) = TestDb::single_kotlin(
            "class Receiver\n@set:kotlin.SinceKotlin(\"2.1\") var Receiver.item: Int get() = 0; set(value) {}\nfun use(r: Receiver) { r.item; r.item = 1 }",
        );
        db.seal_workspace();
        let id = CompilationId {
            module: "fixture".into(),
            name: "main".into(),
        };
        let options = KotlincOptions::parse(&[format!("-api-version={api}")]);
        let table = FileCompilations::new(
            db.db(),
            BTreeMap::from([(file.file_id(db.db()), id.clone())]),
            BTreeMap::from([(
                id,
                Compilation {
                    kotlinc: Some(Arc::new(options)),
                    ..Compilation::default()
                },
            )]),
        );
        db.db_mut().set_file_compilations(table);
        let mut ctx = context(&db, file, 2);
        let receiver_ty = nominal(&ctx, "Receiver");
        let int = InferTy::Resolved(ctx.value_type(PrimitiveType::Int));
        let accesses: Vec<_> = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .filter_map(|(id, e)| match e {
                Expr::FieldAccess { receiver, name, .. } if name == "item" => Some((id, *receiver)),
                _ => None,
            })
            .collect();
        assert_eq!(accesses.len(), 2);
        assert_eq!(
            accesses
                .iter()
                .filter(|(at, _)| ctx.is_assignment_target(*at))
                .count(),
            1
        );
        for (at, receiver) in accesses {
            ctx.in_progress
                .record_expr(receiver, InferTy::Resolved(receiver_ty));
            let allowed = !ctx.is_assignment_target(at) || available;
            assert_eq!(
                extension_property_attribution::infer_access::<InferenceWalk>(
                    &mut ctx,
                    at,
                    receiver,
                    receiver_ty,
                    "item"
                ),
                allowed.then_some(int.clone())
            );
            assert_eq!(ctx.in_progress.field_resolutions.get(at).is_some(), allowed);
        }
        assert!(ctx.in_progress.diagnostics.is_empty());
    }
}
