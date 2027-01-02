// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn explicit_context_binding_resolves_written_type_and_error_type() {
    let (mut db, file) = TestDb::single_kotlin("class A\nfun use(first:A, second:Absent) {} ");
    db.seal_workspace();
    let mut ctx = context(&db, file, 1);
    let first = ctx.bwsm.body.params[0];
    let second = ctx.bwsm.body.params[1];
    let binding = |pat| match ctx.bwsm.body.pats[pat] {
        Pat::Bind { binding, .. } => binding,
        _ => panic!("parameter binding"),
    };
    let bindings = [binding(first), binding(second)];
    let expected = nominal(&ctx, "A");
    let tree = vlie_item_tree::queries::item_tree(ctx.db, file);
    let Item::Function(declaration) = &tree.items[1] else {
        panic!("function")
    };
    let params = [
        (first, declaration.params[0].type_ref.clone()),
        (second, declaration.params[1].type_ref.clone()),
    ];
    context_parameter_binding::bind_context_params::<InferenceWalk>(&mut ctx, &params, None);
    assert_eq!(
        ctx.binding_types.get(&bindings[0]),
        Some(&InferTy::Resolved(expected))
    );
    assert_eq!(
        ctx.binding_types.get(&bindings[1]),
        Some(&InferTy::Resolved(Type::new_error(ctx.db)))
    );
}

#[test]
fn lambda_without_signature_does_not_bind_context_parameters() {
    let (mut db, file) = TestDb::single_kotlin("fun use() { val f = { x: Int -> x } }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let lambda = expression(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    callback_candidate_filtering::bind_lambda_context_params::<InferenceWalk>(&mut ctx, lambda);
    assert!(ctx.binding_types.is_empty());
}

#[test]
fn accessor_parameters_receive_declared_property_type() {
    let (mut db, file) = TestDb::single_kotlin(
        "class A\nvar thing: A = A()\n    set(value) { field = value }\nfun use() {}",
    );
    db.seal_workspace();
    let mut ordinary = context(&db, file, 2);
    let db = db.db();
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let Item::Property(property) = &tree.items[1] else {
        panic!("property declared")
    };
    assert!(!accessor_parameter_binding::bind_accessor_params::<
        InferenceWalk,
    >(&mut ordinary, property));
    let func = FunctionLoc::accessor(db, file.file_id(db), ItemLoc::top_level(1), 0, true);
    let mut ctx = InferenceContext::new(
        db,
        func,
        vlie_hir_queries::function_body(db, func),
        vlie_name_resolution::file_import_map(db, file),
    );
    let expected = InferTy::Resolved(nominal(&ctx, "A"));
    let pat = ctx.bwsm.body.params[0];
    let Pat::Bind { binding, .. } = ctx.bwsm.body.pats[pat] else {
        panic!("setter value binding")
    };
    let field = ctx.bwsm.body.backing_field.expect("setter backing field");
    assert!(accessor_parameter_binding::bind_accessor_params::<
        InferenceWalk,
    >(&mut ctx, property));
    assert_eq!(ctx.binding_types.get(&binding), Some(&expected));
    assert_eq!(ctx.binding_types.get(&field), Some(&expected));
}

#[test]
fn coverage_accessor_uses_explicit_storage_type_instead_of_public_type() {
    let (mut db, file) = TestDb::single_kotlin(
        "open class Public\nclass Stored: Public()\nval thing: Public\n    field: Stored = Stored()\n    get() = field",
    );
    db.seal_workspace();
    let db = db.db();
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let Item::Property(property) = &tree.items[2] else {
        panic!("property declared")
    };
    assert!(property.explicit_field.is_some());
    let func = FunctionLoc::accessor(db, file.file_id(db), ItemLoc::top_level(2), 0, false);
    let mut ctx = vlie_test_mocks::inference::context_for_function(db, file, func);
    let field = ctx.bwsm.body.backing_field.expect("getter backing field");
    let stored = InferTy::Resolved(nominal(&ctx, "Stored"));
    assert!(ctx.binding_types.is_empty());
    assert!(accessor_parameter_binding::bind_accessor_params::<
        InferenceWalk,
    >(&mut ctx, property));
    assert_eq!(ctx.binding_types.get(&field), Some(&stored));
    assert!(ctx.bwsm.body.params.is_empty());
    assert_eq!(ctx.binding_types.len(), 1);
}

#[test]
fn coverage_context_binding_empty_and_positioned_type_lookup() {
    let (mut db, file) = TestDb::single_kotlin("class A\nfun use(value: A) { value }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 1);
    let pat = ctx.bwsm.body.params[0];
    let Pat::Bind { binding, .. } = ctx.bwsm.body.pats[pat] else {
        panic!("parameter binding")
    };
    let expected = InferTy::Resolved(nominal(&ctx, "A"));
    let tree = vlie_item_tree::queries::item_tree(ctx.db, file);
    let Item::Function(declaration) = &tree.items[1] else {
        panic!("function")
    };
    let at = ctx.pat_position(pat);
    assert!(at.is_some());
    context_parameter_binding::bind_context_params::<InferenceWalk>(&mut ctx, &[], at);
    assert!(ctx.binding_types.is_empty());
    context_parameter_binding::bind_context_params::<InferenceWalk>(
        &mut ctx,
        &[(pat, declaration.params[0].type_ref.clone())],
        at,
    );
    assert_eq!(ctx.binding_types.get(&binding), Some(&expected));
    assert_eq!(ctx.binding_types.len(), 1);
}

#[test]
fn coverage_more_accessor_without_written_storage_type_reads_initializer() {
    check_inferred_storage_type(false);
}

#[test]
fn coverage_more_accessor_uses_inferred_storage_type_when_initializer_resolves() {
    check_inferred_storage_type(true);
}

fn check_inferred_storage_type(inferred: bool) {
    let (mut db, file) = TestDb::single_kotlin(
        "open class Public\nclass Stored: Public()\nval thing: Public\n    field = Stored()\n    get() = field",
    );
    db.seal_workspace();
    let db = db.db();
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let Item::Property(property) = &tree.items[2] else {
        panic!("property declared")
    };
    assert!(property.explicit_field.is_some());
    assert!(property.stored_type_ref().is_none());
    assert!(property.has_value());
    let property_body = FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(2), 0);
    let func = FunctionLoc::accessor(db, file.file_id(db), ItemLoc::top_level(2), 0, false);
    let mut ctx = vlie_test_mocks::inference::context_for_function(db, file, func);
    let field = ctx.bwsm.body.backing_field.expect("getter backing field");
    let expected = if inferred {
        InferTy::Resolved(nominal(&ctx, "Stored"))
    } else {
        ctx.error_ty()
    };
    let mut bind =
        || accessor_parameter_binding::bind_accessor_params::<InferenceWalk>(&mut ctx, property);
    if inferred {
        assert!(vlie_test_mocks::inference::with_body_return_type(
            |db, func| {
                assert_eq!(
                    func,
                    FunctionLoc::of_member(db, func.file(db), ItemLoc::top_level(2), 0)
                );
                let stored =
                    vlie_declaration_index::resolve_type_id(db, "", "Stored").expect("stored type");
                Some(vlie_test_mocks::inference::nominal(
                    db,
                    stored,
                    vlie_type_model::Nullability::NotNull,
                ))
            },
            bind,
        ));
    } else {
        assert!(bind());
    }
    assert_eq!(ctx.binding_types.get(&field), Some(&expected));
    assert_eq!(ctx.viewed_implicit_return_type(file, property_body), None);
    let (result, _) = ctx.fixup_with_lowering_facts(
        Vec::new(),
        |_, _| Vec::new(),
        |_| vlie_inference_context::BodyLoweringFacts::empty(),
    );
    assert_eq!(result.implicit_returns_read(), &[property_body]);
}
