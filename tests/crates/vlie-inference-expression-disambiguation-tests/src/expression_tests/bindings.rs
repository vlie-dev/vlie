// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{Expr, FunctionLoc, Pat};
use vlie_inference_context::InferenceContext;
use vlie_inference_expression_disambiguation::{
    accessor_parameter_binding, callback_candidate_filtering, context_parameter_binding,
    extension_property_attribution, path_and_field_attribution, patterns,
};
use vlie_item_tree::Item;
use vlie_test_mocks::{InferenceWalk, TestDb};
use vlie_type_model::{InferTy, PrimitiveType, Type};

use super::{context, expression, nominal};

#[test]
fn binding_pattern_receives_scrutinee_type() {
    let (mut db, file) = TestDb::single_kotlin("class A\nfun use(value: A) { value }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 1);
    let pat = ctx.bwsm.body.params[0];
    let Pat::Bind { binding, .. } = ctx.bwsm.body.pats[pat] else {
        panic!("parameter binding")
    };
    let ty = InferTy::Resolved(nominal(&ctx, "A"));
    assert!(!ctx.binding_types.contains_key(&binding));
    patterns::infer_pat::<InferenceWalk>(&mut ctx, pat, ty.clone());
    assert_eq!(ctx.binding_types.get(&binding), Some(&ty));
}

#[test]
fn java_type_pattern_uses_tested_type_not_scrutinee_type() {
    let (mut db, file) = TestDb::single_java(
        "class Test { int f(Object x) { return switch(x) { case Test t -> 1; default -> 0; }; } }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let (pat, binding) = ctx
        .bwsm
        .body
        .pats
        .iter()
        .find_map(|(id, pat)| match pat {
            Pat::TypeTest {
                binding: Some(binding),
                ..
            } => Some((id, *binding)),
            _ => None,
        })
        .expect("binding type test");
    let expected = nominal(&ctx, "Test");
    let scrutinee = InferTy::Resolved(Type::new_error(ctx.db));
    patterns::infer_pat::<InferenceWalk>(&mut ctx, pat, scrutinee);
    let Some(InferTy::Resolved(actual)) = ctx.binding_types.get(&binding) else {
        panic!("expected narrowed binding type")
    };
    assert_eq!(actual.kind(ctx.db), expected.kind(ctx.db));
    assert_eq!(
        ctx.in_progress
            .type_ref_resolutions
            .get(&vlie_hir_queries::TypeRefSource::Pattern { pat }),
        Some(actual)
    );
}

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
fn path_attribution_reads_pretyped_local_binding() {
    let (mut db, file) = TestDb::single_kotlin("class A\nfun use(value: A) { value }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 1);
    let pat = ctx.bwsm.body.params[0];
    let expected = InferTy::Resolved(nominal(&ctx, "A"));
    patterns::infer_pat::<InferenceWalk>(&mut ctx, pat, expected.clone());
    let id = expression(
        &ctx,
        |e| matches!(e, Expr::Path(path) if path.segments.len() == 1 && path.segments[0] == "value"),
    );
    assert!(path_and_field_attribution::names_a_value_or_type::<
        InferenceWalk,
    >(&ctx, id, "value"));
    assert!(path_and_field_attribution::names_a_value_or_type::<
        InferenceWalk,
    >(&ctx, id, "A"));
    assert!(!path_and_field_attribution::names_a_value_or_type::<
        InferenceWalk,
    >(&ctx, id, "Absent"));
    assert_eq!(
        path_and_field_attribution::infer_path::<InferenceWalk>(&mut ctx, id, &["value".into()]),
        expected
    );
    assert_eq!(
        path_and_field_attribution::infer_path::<InferenceWalk>(&mut ctx, id, &[]),
        InferTy::Resolved(Type::new_error(ctx.db))
    );
}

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
fn java_unresolved_value_and_qualifier_report_distinct_diagnostics() {
    use vlie_diagnostics::DiagnosticKind;

    let (mut db, file) =
        TestDb::single_java("class C { int f() { return absent + unknown.pkg.value; } }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    for (name, kind) in [
        ("absent", DiagnosticKind::UnresolvedName),
        ("unknown", DiagnosticKind::UnresolvedQualifierSegment),
    ] {
        let id = expression(
            &ctx,
            |e| matches!(e, Expr::Path(path) if path.segments.len() == 1 && path.segments[0] == name),
        );
        let ty =
            path_and_field_attribution::infer_path::<InferenceWalk>(&mut ctx, id, &[name.into()]);
        assert!(matches!(ty, InferTy::Resolved(t) if t.has_error(ctx.db)));
        let diagnostic = ctx
            .in_progress
            .diagnostics
            .last()
            .expect("unresolved name diagnostic");
        assert_eq!(diagnostic.kind, kind);
        assert_eq!(diagnostic.args[0], name);
    }
}

#[test]
fn java_ambiguous_inherited_field_and_static_context_emit_diagnostics() {
    use vlie_diagnostics::DiagnosticKind;

    let (mut db, file) = TestDb::single_java(
        "interface Left { int item = 1; } interface Right { int item = 2; } class C implements Left, Right { int instance; static int f() { return item + instance; } }",
    );
    db.seal_workspace();
    let func = vlie_hir_queries::file_functions(db.db(), file).into_iter().find(|func| {
        vlie_hir_queries::function_body(db.db(), *func).body.exprs.iter().any(|(_, e)| matches!(e, Expr::Path(path) if path.segments.len() == 1 && path.segments[0] == "instance"))
    }).expect("function referring to instance field");
    let mut ctx = vlie_test_mocks::inference::context_for_function(db.db(), file, func);
    for (name, kind) in [
        ("item", DiagnosticKind::AmbiguousReference),
        (
            "instance",
            DiagnosticKind::NonStaticReferenceFromStaticContext,
        ),
    ] {
        let id = expression(
            &ctx,
            |e| matches!(e, Expr::Path(path) if path.segments.len() == 1 && path.segments[0] == name),
        );
        let ty =
            path_and_field_attribution::infer_path::<InferenceWalk>(&mut ctx, id, &[name.into()]);
        assert_eq!(ty, InferTy::Resolved(ctx.value_type(PrimitiveType::Int)));
        assert!(
            ctx.in_progress
                .diagnostics
                .iter()
                .any(|d| d.kind == kind && d.range == ctx.expr_diagnostic_range(id)),
            "{name}: {:?}",
            ctx.in_progress.diagnostics
        );
    }
}

#[test]
fn kotlin_missing_package_member_and_bare_read_report_unresolved_reference() {
    use vlie_diagnostics::DiagnosticKind;

    let mut db = TestDb::new();
    db.add_kotlin("package p\nclass Present");
    let (file, _) = db.add_kotlin("fun use() { absent; p.missing }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let absent = expression(
        &ctx,
        |e| matches!(e, Expr::Path(path) if path.segments.len() == 1 && path.segments[0] == "absent"),
    );
    assert!(
        matches!(path_and_field_attribution::infer_path::<InferenceWalk>(&mut ctx, absent, &["absent".into()]), InferTy::Resolved(t) if t.has_error(ctx.db))
    );
    let field = expression(
        &ctx,
        |e| matches!(e, Expr::FieldAccess { name, .. } if name == "missing"),
    );
    let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[field] else {
        panic!("field access")
    };
    path_and_field_attribution::infer_path::<InferenceWalk>(&mut ctx, receiver, &["p".into()]);
    assert!(matches!(
        ctx.in_progress.path_resolutions.get(receiver),
        Some(vlie_name_resolution::ResolvedName::Package(package))
            if package.segments().iter().map(|name| name.as_str()).eq(["p"])
    ));
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    path_and_field_attribution::report_missing_package_member(&mut ctx, field, receiver, "missing");
    assert_eq!(ctx.in_progress.diagnostics.len(), 2);
    for (diagnostic, name) in ctx
        .in_progress
        .diagnostics
        .iter()
        .zip(["absent", "missing"])
    {
        assert_eq!(diagnostic.kind, DiagnosticKind::KUnresolvedReference);
        assert_eq!(diagnostic.args[0], name);
    }
}

#[test]
fn when_pattern_resolves_enum_shorthand_and_reports_competing_value() {
    use vlie_diagnostics::DiagnosticKind;

    let (mut db, file) = TestDb::single_kotlin(
        "enum class Color { RED }\nfun ok(c: Color) = when(c) { RED -> 1; else -> 0 }\nfun ambiguous(c: Color, RED: Int) = when(c) { RED -> 1; else -> 0 }",
    );
    db.seal_workspace();
    use std::{collections::BTreeMap, sync::Arc};
    use vlie_salsa::{Compilation, CompilationId, FileCompilations, KotlincOptions};
    let id = CompilationId {
        module: "fixture".into(),
        name: "main".into(),
    };
    let options = KotlincOptions::parse(&["-Xcontext-sensitive-resolution".to_string()]);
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
    for (item, ambiguous) in [(1, false), (2, true)] {
        let mut ctx = context(&db, file, item);
        let color = nominal(&ctx, "Color");
        let (pat, expr) = ctx.bwsm.body.pats.iter().find_map(|(id, pat)| match pat {
            Pat::Literal(e) if matches!(&ctx.bwsm.body.exprs[*e], Expr::Path(path) if path.segments.len() == 1 && path.segments[0] == "RED") => Some((id, *e)),
            _ => None,
        }).expect("when pattern");
        if ambiguous {
            let red = ctx.bwsm.body.params[1];
            let int = InferTy::Resolved(ctx.value_type(PrimitiveType::Int));
            patterns::infer_pat::<InferenceWalk>(&mut ctx, red, int.clone());
            patterns::infer_pat::<InferenceWalk>(&mut ctx, pat, InferTy::Resolved(color));
            assert_eq!(ctx.expr_ty(expr), int);
            let diagnostic = ctx
                .in_progress
                .diagnostics
                .last()
                .expect("contextual ambiguity");
            assert_eq!(
                diagnostic.kind,
                DiagnosticKind::KContextSensitiveResolutionAmbiguity
            );
            assert_eq!(diagnostic.range, ctx.expr_diagnostic_range(expr));
        } else {
            patterns::infer_pat::<InferenceWalk>(&mut ctx, pat, InferTy::Resolved(color));
            assert_eq!(ctx.expr_ty(expr), InferTy::Resolved(color));
            assert!(ctx.in_progress.diagnostics.is_empty());
            assert!(
                matches!(ctx.in_progress.path_resolutions.get(expr), Some(vlie_name_resolution::ResolvedName::Member { owner, .. }) if *owner == super::class(&ctx, "Color"))
            );
        }
    }
}

#[test]
fn narrowed_receiver_resolves_field_and_records_member() {
    let (mut db, file) = TestDb::single_kotlin(
        "open class Base\nclass Sub: Base() { val item: Base = this }\nfun use(b:Base) { b.item }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 2);
    let field = expression(
        &ctx,
        |e| matches!(e, Expr::FieldAccess { name, .. } if name == "item"),
    );
    let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[field] else {
        panic!("field access")
    };
    let base = nominal(&ctx, "Base");
    let sub = nominal(&ctx, "Sub");
    assert_eq!(
        path_and_field_attribution::resolve_field_on_narrowed::<InferenceWalk>(
            &mut ctx, field, receiver, base, "item"
        ),
        None
    );
    assert_eq!(
        path_and_field_attribution::resolve_field_on_narrowed::<InferenceWalk>(
            &mut ctx, field, receiver, sub, "item"
        ),
        Some(InferTy::Resolved(base))
    );
    let (owner, _) = ctx
        .in_progress
        .field_resolutions
        .get(field)
        .and_then(|resolved| *resolved)
        .expect("recorded member");
    assert_eq!(owner, super::class(&ctx, "Sub"));
}

#[test]
fn java_selected_field_preserves_type_and_reports_instance_qualification_only_for_instance_field() {
    use vlie_declaration_types::FieldScope;
    use vlie_diagnostics::DiagnosticKind;
    use vlie_inference_candidate_preparation::value_member_lookup::select_field;

    let (mut db, file) = TestDb::single_java(
        "class Holder { int value; static int shared; } class Use { int f() { return Holder.value + Holder.shared; } }",
    );
    db.seal_workspace();
    let func = vlie_hir_queries::file_functions(db.db(), file)
        .into_iter()
        .find(|func| {
            vlie_hir_queries::function_body(db.db(), *func)
                .body
                .exprs
                .iter()
                .any(|(_, e)| matches!(e, Expr::FieldAccess { name, .. } if name == "value"))
        })
        .expect("field reader");
    let mut ctx = vlie_test_mocks::inference::context_for_function(db.db(), file, func);
    let holder = nominal(&ctx, "Holder");
    let owner = super::class(&ctx, "Holder");
    let int = ctx.value_type(PrimitiveType::Int);
    for (name, expected_error) in [("value", true), ("shared", false)] {
        let at = expression(
            &ctx,
            |e| matches!(e, Expr::FieldAccess { name: field, .. } if field == name),
        );
        let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[at] else {
            panic!("field access")
        };
        ctx.in_progress
            .record_expr(receiver, InferTy::Resolved(holder));
        ctx.in_progress.record_type_name(receiver, owner);
        let selected = select_field(&ctx, holder, name, FieldScope::Any).expect("declared field");
        let index = selected.member_index;
        assert_eq!(
            path_and_field_attribution::finish_selected_field::<InferenceWalk>(
                &mut ctx, at, receiver, name, selected
            ),
            InferTy::Resolved(int)
        );
        assert_eq!(
            ctx.in_progress.field_resolutions.get(at),
            Some(&Some((owner, index)))
        );
        assert_eq!(
            ctx.in_progress.diagnostics.iter().any(|d| d.kind
                == DiagnosticKind::NonStaticReferenceFromStaticContext
                && d.range == ctx.expr_diagnostic_range(at)),
            expected_error
        );
        assert!(!ctx.in_progress.dispatch_receiver_types.contains_key(&at));
    }
}

#[test]
fn kotlin_selected_property_records_dispatch_receiver_and_projected_value_type() {
    use vlie_declaration_types::FieldScope;
    use vlie_inference_candidate_preparation::value_member_lookup::select_field;
    use vlie_type_model::{Nullability, TypeArg, TypeKind};

    let (mut db, file) = TestDb::single_kotlin(
        "class Value\nclass Holder<T>(val item:T)\nfun use(holder:Holder<Value>) { holder.item }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 2);
    let owner = super::class(&ctx, "Holder");
    let value = nominal(&ctx, "Value");
    let holder = Type::new(
        ctx.db,
        TypeKind::Applied {
            base: owner,
            outer: None,
            args: Box::new([TypeArg::Invariant(value)]),
        },
        Nullability::NotNull,
    );
    let field = expression(
        &ctx,
        |e| matches!(e, Expr::FieldAccess { name, .. } if name == "item"),
    );
    let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[field] else {
        panic!("field")
    };
    ctx.in_progress
        .record_expr(receiver, InferTy::Resolved(holder));
    let selected =
        select_field(&ctx, holder, "item", FieldScope::InstanceOnly).expect("projected property");
    let index = selected.member_index;
    assert_eq!(selected.ty, value);
    assert_eq!(
        path_and_field_attribution::finish_selected_field::<InferenceWalk>(
            &mut ctx, field, receiver, "item", selected
        ),
        InferTy::Resolved(value)
    );
    assert_eq!(
        ctx.in_progress.field_resolutions.get(field),
        Some(&Some((owner, index)))
    );
    assert_eq!(
        ctx.in_progress.dispatch_receiver_types.get(&field),
        Some(&holder)
    );
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn star_projected_extension_receiver_property_preserves_declared_bound_nullability() {
    for (bound, nullability) in [
        ("", vlie_type_model::Nullability::Nullable),
        (": Any", vlie_type_model::Nullability::NotNull),
    ] {
        let source = format!(
            "class Box<T {bound}>(val content: T)\n\
             fun Box<*>.read() = content"
        );
        let (mut db, file) = TestDb::single_kotlin(&source);
        db.seal_workspace();
        let mut ctx = context(&db, file, 1);
        let read = expression(
            &ctx,
            |e| matches!(e, Expr::Path(path) if path.segments[0] == "content"),
        );
        let result = path_and_field_attribution::infer_path::<InferenceWalk>(
            &mut ctx,
            read,
            &["content".into()],
        );
        let InferTy::Resolved(ty) = result else {
            panic!("projected property: {source}");
        };
        assert!(
            ty.is_bare(ctx.db, vlie_salsa::WellKnownType::KotlinAny),
            "{source}"
        );
        assert_eq!(ty.nullability(ctx.db), nullability, "{source}");
        assert!(
            matches!(ctx.in_progress.path_resolutions.get(read),
                Some(vlie_name_resolution::ResolvedName::Extension { receiver, .. })
                    if *receiver == super::class(&ctx, "Box")),
            "{source}"
        );
        assert!(ctx.in_progress.diagnostics.is_empty(), "{source}");
    }
}

#[test]
fn star_projected_extension_receiver_property_preserves_intersection_nullability() {
    use vlie_type_model::{Nullability, TypeKind};

    for (second_bound, nullability) in
        [("I2?", Nullability::Nullable), ("I2", Nullability::NotNull)]
    {
        let source = format!(
            "interface I1\n\
             interface I2\n\
             class Box<T>(val content: T) where T : I1?, T : {second_bound}\n\
             fun Box<*>.read() = content"
        );
        let (mut db, file) = TestDb::single_kotlin(&source);
        db.seal_workspace();
        let mut ctx = context(&db, file, 3);
        let read = expression(
            &ctx,
            |e| matches!(e, Expr::Path(path) if path.segments[0] == "content"),
        );
        let result = path_and_field_attribution::infer_path::<InferenceWalk>(
            &mut ctx,
            read,
            &["content".into()],
        );
        let InferTy::Resolved(ty) = result else {
            panic!("projected property: {source}");
        };
        let TypeKind::Intersection(parts) = ty.kind(ctx.db) else {
            panic!("intersection of declared bounds: {source}");
        };
        assert_eq!(parts.len(), 2, "{source}");
        assert!(
            parts.contains(
                &nominal(&ctx, "I1").with_top_nullability(ctx.db, Nullability::Nullable,)
            )
        );
        assert!(parts.contains(&nominal(&ctx, "I2").with_top_nullability(ctx.db, nullability,)));
        assert_eq!(ty.nullability(ctx.db), nullability, "{source}");
        assert!(ctx.in_progress.diagnostics.is_empty(), "{source}");
    }
}
