// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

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
    path_and_field_attribution::report_missing_package_member::<InferenceWalk>(
        &mut ctx, field, receiver, "missing",
    );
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
fn coverage_local_path_keeps_unsolved_binding_and_write_types() {
    use vlie_hir_queries::{NarrowTarget, Narrowing};
    use vlie_type_model::Nullability;

    let (mut db, file) =
        TestDb::single_kotlin("class A\nfun use() { var x: A? = null; x; x = null }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 1);
    let binding = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name == "x").then_some(id))
        .expect("local property");
    let paths: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| {
            matches!(e, Expr::Path(path) if path.segments[0] == "x").then_some(id)
        })
        .collect();
    let read = *paths
        .iter()
        .find(|&&id| !ctx.is_assignment_target(id))
        .expect("read");
    let write = *paths
        .iter()
        .find(|&&id| ctx.is_assignment_target(id))
        .expect("write");
    let missing =
        path_and_field_attribution::infer_path::<InferenceWalk>(&mut ctx, read, &["x".into()]);
    assert_eq!(missing, InferTy::Resolved(Type::new_error(ctx.db)));
    let variable = ctx.table.fresh_var();
    ctx.binding_types.insert(binding, variable.clone());
    assert_eq!(
        path_and_field_attribution::infer_path::<InferenceWalk>(&mut ctx, read, &["x".into()]),
        variable
    );
    let nonnull = nominal(&ctx, "A");
    let nullable = nonnull.with_top_nullability(ctx.db, Nullability::Nullable);
    ctx.binding_types
        .insert(binding, InferTy::Resolved(nullable));
    ctx.refinements
        .narrow_target(&NarrowTarget::Local(binding), Narrowing::NotNull);
    assert_eq!(
        path_and_field_attribution::infer_path::<InferenceWalk>(&mut ctx, read, &["x".into()]),
        InferTy::Resolved(nonnull)
    );
    assert!(ctx.smart_cast_reads.contains(&read));
    assert_eq!(
        path_and_field_attribution::infer_path::<InferenceWalk>(&mut ctx, write, &["x".into()]),
        InferTy::Resolved(nullable)
    );
    assert!(!ctx.smart_cast_reads.contains(&write));
    assert_eq!(
        ctx.binding_types.get(&binding),
        Some(&InferTy::Resolved(nullable))
    );
}

#[test]
fn coverage_java_type_variable_qualifier_uses_member_declaring_bound() {
    let (mut db, file) = TestDb::single_java(
        "class Bound { static int value; } class Use<T extends Bound> { int f() { return T.value; } }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 1);
    let at = expression(
        &ctx,
        |e| matches!(e, Expr::Path(path) if path.segments[0] == "T"),
    );
    let bound = super::class(&ctx, "Bound");
    let expected = InferTy::Resolved(nominal(&ctx, "Bound"));
    assert_eq!(
        path_and_field_attribution::infer_path::<InferenceWalk>(&mut ctx, at, &["T".into()]),
        expected
    );
    assert_eq!(ctx.in_progress.type_name(at), Some(bound));
    assert_eq!(
        ctx.in_progress.path_resolutions.get(at),
        Some(&vlie_name_resolution::ResolvedName::Type(bound))
    );
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn coverage_kotlin_classifier_value_requires_companion_but_qualifier_does_not() {
    use vlie_diagnostics::DiagnosticKind;
    use vlie_type_model::TypeKind;

    let (mut db, file) = TestDb::single_kotlin(
        "class Without { class Nested }\nclass With { companion object {} }\nfun use() { Without; With; Without.Nested }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 2);
    let qualifier = expression(
        &ctx,
        |e| matches!(e, Expr::FieldAccess { name, .. } if name == "Nested"),
    );
    let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[qualifier] else {
        panic!("classifier qualifier")
    };
    let without = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| {
            (id != receiver && matches!(e, Expr::Path(path) if path.segments[0] == "Without"))
                .then_some(id)
        })
        .expect("bare classifier");
    let with = expression(
        &ctx,
        |e| matches!(e, Expr::Path(path) if path.segments[0] == "With"),
    );
    let without_id = super::class(&ctx, "Without");
    let expected = InferTy::Resolved(nominal(&ctx, "Without"));
    assert_eq!(
        path_and_field_attribution::infer_path::<InferenceWalk>(
            &mut ctx,
            receiver,
            &["Without".into()]
        ),
        expected
    );
    assert_eq!(ctx.in_progress.type_name(receiver), Some(without_id));
    assert!(ctx.in_progress.diagnostics.is_empty());
    let companion =
        vlie_declaration_index::companion_type_id_in(ctx.db, ctx.view, super::class(&ctx, "With"))
            .expect("companion");
    assert!(
        matches!(path_and_field_attribution::infer_path::<InferenceWalk>(&mut ctx, with, &["With".into()]), InferTy::Resolved(t) if matches!(t.kind(ctx.db), TypeKind::Applied { base, .. } if *base == companion))
    );
    assert!(!ctx.in_progress.is_type_name(with));
    assert!(
        matches!(path_and_field_attribution::infer_path::<InferenceWalk>(&mut ctx, without, &["Without".into()]), InferTy::Resolved(t) if t.has_error(ctx.db))
    );
    assert_eq!(ctx.in_progress.type_name(without), Some(without_id));
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KNoCompanionObject
    );
}

#[test]
fn coverage_script_path_reads_written_property_type() {
    let mut db = TestDb::new();
    let (file, id) = db.add_file_lang(
        "class Value\nval thing: Value = Value()\nfun use() = thing",
        vlie_salsa::Language::KotlinScript,
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 2);
    let at = expression(
        &ctx,
        |e| matches!(e, Expr::Path(path) if path.segments[0] == "thing"),
    );
    let expected = InferTy::Resolved(nominal(&ctx, "Value"));
    assert_eq!(
        path_and_field_attribution::infer_path::<InferenceWalk>(&mut ctx, at, &["thing".into()]),
        expected
    );
    assert_eq!(
        ctx.in_progress.path_resolutions.get(at),
        Some(&vlie_name_resolution::ResolvedName::ScriptProperty {
            file: id,
            item_index: 1
        })
    );
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn coverage_java_ambiguous_type_qualifier_reports_at_base() {
    use vlie_diagnostics::DiagnosticKind;

    let mut db = TestDb::new();
    db.add_java("package p; public class Holder { public static int item; }");
    db.add_java("package q; public class Holder { public static int item; }");
    let (file, _) =
        db.add_java("import p.*; import q.*; class Use { int f() { return Holder.item; } }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let receiver = expression(
        &ctx,
        |e| matches!(e, Expr::Path(path) if path.segments[0] == "Holder"),
    );
    let result = path_and_field_attribution::infer_path::<InferenceWalk>(
        &mut ctx,
        receiver,
        &["Holder".into()],
    );
    assert!(matches!(result, InferTy::Resolved(ty) if ty.has_error(ctx.db)));
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    let diagnostic = &ctx.in_progress.diagnostics[0];
    assert_eq!(diagnostic.kind, DiagnosticKind::AmbiguousReference);
    let names = ctx
        .java_sites()
        .dotted_names_in_body(&receiver)
        .expect("qualifier names");
    assert_eq!(names[0].0, "Holder");
    assert_eq!(diagnostic.range, names[0].1);
}

#[test]
fn coverage_java_field_is_not_ambiguous_with_inherited_same_named_method() {
    let (mut db, file) = TestDb::single_java(
        "interface Values { int item = 1; } interface Actions { int item(); } abstract class Use implements Values, Actions { int f() { return item; } }",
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
        .expect("field reader");
    let mut ctx = vlie_test_mocks::inference::context_for_function(db.db(), file, func);
    let read = expression(
        &ctx,
        |e| matches!(e, Expr::Path(path) if path.segments[0] == "item"),
    );
    let int = InferTy::Resolved(ctx.value_type(PrimitiveType::Int));
    let owner = super::class(&ctx, "Values");
    assert_eq!(
        path_and_field_attribution::infer_path::<InferenceWalk>(&mut ctx, read, &["item".into()]),
        int
    );
    assert!(ctx.in_progress.diagnostics.is_empty());
    assert!(
        matches!(ctx.in_progress.path_resolutions.get(read), Some(vlie_name_resolution::ResolvedName::Member { owner: actual, .. }) if *actual == owner)
    );
}

#[test]
fn coverage_package_property_uses_source_identity_and_respects_shadowing() {
    use vlie_declaration_index::KotlinApiUseSite;

    let mut db = TestDb::new();
    let (_, package_file) = db.add_kotlin("package p\nval item: Int = 0\nprivate val hidden: Int = 1\nfun function() = 0\nval String.extension: Int get() = 0");
    let (file, _) = db.add_kotlin(
        "fun use() { p.item; p.hidden; p.function; p.extension }\nfun shadow(p: Int) { p.item }",
    );
    db.seal_workspace();
    for (index, shadow) in [(0, false), (1, true)] {
        let ctx = context(&db, file, index);
        let item = expression(
            &ctx,
            |e| matches!(e, Expr::FieldAccess { name, .. } if name == "item"),
        );
        let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[item] else {
            panic!("access")
        };
        let result = path_and_field_attribution::package_qualified_property::<InferenceWalk>(
            &ctx,
            item,
            receiver,
            "item",
            KotlinApiUseSite::Read,
        );
        if shadow {
            assert!(result.is_none());
            continue;
        }
        let property = result.expect("public package property");
        assert_eq!(property.source, Some(package_file));
        assert_eq!(property.index, 0);
        assert_eq!(
            ctx.type_decl(property.owner)
                .member(ctx.db, property.index)
                .expect("member")
                .name
                .as_str(),
            "item"
        );
        for name in ["hidden", "function", "extension", "absent"] {
            assert!(
                path_and_field_attribution::package_qualified_property::<InferenceWalk>(
                    &ctx,
                    item,
                    receiver,
                    name,
                    KotlinApiUseSite::Read
                )
                .is_none(),
                "{name}"
            );
        }
    }
}

#[test]
fn coverage_missing_package_member_defers_qualifier_walk_and_shadowed_receiver() {
    let mut db = TestDb::new();
    db.add_kotlin("package p\nclass Value\ntypealias Alias = Value\nval existing: Int = 0");
    db.add_kotlin("package p.child\nclass Child");
    let (file, _) = db.add_kotlin("fun make() = 0\nfun use() { make().missing; unknown.missing; p.Alias; p.child; p.existing; p.unknown.member }\nfun shadow(p: Int) { p.missing }");
    db.seal_workspace();
    for index in [1, 2] {
        let mut ctx = context(&db, file, index);
        let fields: Vec<_> = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .filter_map(|(id, e)| match e {
                Expr::FieldAccess { receiver, name } if name != "member" => {
                    Some((id, *receiver, name.clone()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(fields.len(), if index == 1 { 6 } else { 1 });
        for (at, receiver, name) in fields {
            path_and_field_attribution::report_missing_package_member::<InferenceWalk>(
                &mut ctx,
                at,
                receiver,
                name.as_str(),
            );
            assert!(ctx.in_progress.diagnostics.is_empty(), "{name}");
        }
    }
}

#[test]
fn coverage_narrowed_receiver_falls_back_to_java_getter_or_extension() {
    let mut db = TestDb::new();
    db.add_java("public class Bean { public Value getItem() { return null; } }");
    db.add_java("public class Value {}");
    let (file, _) = db.add_kotlin("class Other\nclass Result\nval Other.item: Result get() = Result()\nfun use(x: Any) { x.item }");
    db.seal_workspace();
    for (receiver_name, return_name) in [("Bean", "Value"), ("Other", "Result")] {
        let mut ctx = context(&db, file, 3);
        let at = expression(
            &ctx,
            |e| matches!(e, Expr::FieldAccess { name, .. } if name == "item"),
        );
        let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[at] else {
            panic!("field access")
        };
        let receiver_ty = nominal(&ctx, receiver_name);
        ctx.in_progress
            .record_expr(receiver, InferTy::Resolved(receiver_ty));
        let answer = path_and_field_attribution::resolve_field_on_narrowed::<InferenceWalk>(
            &mut ctx,
            at,
            receiver,
            receiver_ty,
            "item",
        );
        let owner = super::class(&ctx, return_name);
        assert!(
            matches!(answer, Some(InferTy::Resolved(ty)) if matches!(ty.kind(ctx.db), vlie_type_model::TypeKind::Applied { base, .. } if *base == owner) || matches!(ty.kind(ctx.db), vlie_type_model::TypeKind::Flexible { lower, .. } if matches!(lower.kind(ctx.db), vlie_type_model::TypeKind::Applied { base, .. } if *base == owner)))
        );
        if receiver_name == "Bean" {
            let (owner, index) = ctx
                .in_progress
                .call_resolutions
                .get(at)
                .and_then(|r| *r)
                .expect("getter resolution");
            assert_eq!(owner, super::class(&ctx, "Bean"));
            assert_eq!(
                ctx.type_decl(owner)
                    .member(ctx.db, index)
                    .expect("getter")
                    .name
                    .as_str(),
                "getItem"
            );
            assert!(ctx.java_properties.contains_key(&at));
        } else {
            assert!(ctx.in_progress.field_resolutions.get(at).is_some());
            assert!(!ctx.java_properties.contains_key(&at));
        }
    }
}

#[test]
fn coverage_more_bare_setter_api_gate_preserves_reads_and_rejects_unavailable_writes() {
    use std::{collections::BTreeMap, sync::Arc};
    use vlie_diagnostics::DiagnosticKind;
    use vlie_inference_candidate_preparation::value_member_lookup::resolve_value_path;
    use vlie_salsa::{Compilation, CompilationId, FileCompilations, KotlincOptions};

    for (api, available) in [("2.0", false), ("2.1", true)] {
        let (mut db, file) = TestDb::single_kotlin(
            "@set:kotlin.SinceKotlin(\"2.1\") var item: Int = 0\nfun use() { item; item = 1 }",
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
        let mut ctx = context(&db, file, 1);
        let paths: Vec<_> = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .filter_map(|(id, e)| {
                matches!(e, Expr::Path(path) if path.segments[0] == "item").then_some(id)
            })
            .collect();
        let read = *paths
            .iter()
            .find(|&&id| !ctx.is_assignment_target(id))
            .expect("read");
        let write = *paths
            .iter()
            .find(|&&id| ctx.is_assignment_target(id))
            .expect("write");
        let int = InferTy::Resolved(ctx.value_type(PrimitiveType::Int));
        assert_eq!(
            path_and_field_attribution::infer_path::<InferenceWalk>(
                &mut ctx,
                read,
                &["item".into()]
            ),
            int
        );
        assert!(ctx.in_progress.diagnostics.is_empty());
        let result = path_and_field_attribution::infer_path::<InferenceWalk>(
            &mut ctx,
            write,
            &["item".into()],
        );
        // The assignment's expected-type lookup must select the same
        // write candidate as expression attribution.
        let assigned_name = resolve_value_path(&ctx, write, "item");
        assert_eq!(
            ctx.in_progress.path_resolutions.get(write),
            Some(&assigned_name)
        );
        if available {
            assert_eq!(result, int);
            assert_eq!(
                ctx.in_progress.path_resolutions.get(write),
                ctx.in_progress.path_resolutions.get(read)
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        } else {
            assert_eq!(result, ctx.error_ty());
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            let diagnostic = &ctx.in_progress.diagnostics[0];
            assert_eq!(diagnostic.kind, DiagnosticKind::KUnresolvedReference);
            assert_eq!(diagnostic.range, ctx.expr_diagnostic_range(write));
            assert_eq!(diagnostic.args[0], "item");
        }
    }
}

#[test]
fn coverage_more_script_property_without_written_type_records_initializer_dependency() {
    check_inferred_script_property(false);
}

#[test]
fn coverage_more_script_property_uses_inferred_initializer_type() {
    check_inferred_script_property(true);
}

fn check_inferred_script_property(inferred: bool) {
    let mut db = TestDb::new();
    let (file, id) = db.add_file_lang(
        "val item = 1\nfun use() = item",
        vlie_salsa::Language::KotlinScript,
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 1);
    let at = expression(
        &ctx,
        |e| matches!(e, Expr::Path(path) if path.segments[0] == "item"),
    );
    let expected_body = FunctionLoc::of_member(ctx.db, id, ItemLoc::top_level(0), 0);
    let expected = if inferred {
        InferTy::Resolved(ctx.value_type(PrimitiveType::Int))
    } else {
        ctx.error_ty()
    };
    let mut infer =
        || path_and_field_attribution::infer_path::<InferenceWalk>(&mut ctx, at, &["item".into()]);
    let actual = if inferred {
        vlie_test_mocks::inference::with_body_return_type(
            |db, func| {
                assert_eq!(
                    func,
                    FunctionLoc::of_member(db, func.file(db), ItemLoc::top_level(0), 0)
                );
                let view = vlie_declaration_index::ClassViewKey::of_file(db, func.file(db));
                Some(vlie_type_views::kotlin_view::value_type(
                    db,
                    view,
                    PrimitiveType::Int,
                ))
            },
            infer,
        )
    } else {
        infer()
    };
    assert_eq!(actual, expected);
    assert_eq!(ctx.viewed_implicit_return_type(file, expected_body), None);
    assert_eq!(
        ctx.in_progress.path_resolutions.get(at),
        Some(&vlie_name_resolution::ResolvedName::ScriptProperty {
            file: id,
            item_index: 0
        })
    );
    assert!(ctx.in_progress.diagnostics.is_empty());
    let (result, _) = ctx.fixup_with_lowering_facts(
        Vec::new(),
        |_, _| Vec::new(),
        |_| vlie_inference_context::BodyLoweringFacts::empty(),
    );
    assert_eq!(result.implicit_returns_read(), &[expected_body]);
}

#[test]
fn coverage_more_nested_package_property_selects_only_terminal_declaration() {
    use vlie_declaration_index::KotlinApiUseSite;

    let mut db = TestDb::new();
    let (_, owner) = db.add_kotlin("package alpha.beta\nvar item: Int = 0");
    db.add_kotlin("package alpha\nclass Other");
    let (file, _) = db.add_kotlin("fun use() { alpha.beta.item; alpha.beta.missing }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    for (name, found) in [("item", true), ("missing", false)] {
        let at = expression(
            &ctx,
            |e| matches!(e, Expr::FieldAccess { name: field, .. } if field == name),
        );
        let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[at] else {
            panic!("nested package access")
        };
        let property = path_and_field_attribution::package_qualified_property::<InferenceWalk>(
            &ctx,
            at,
            receiver,
            name,
            KotlinApiUseSite::Write,
        );
        assert_eq!(
            property.as_ref().map(|p| p.source),
            found.then_some(Some(owner))
        );
        path_and_field_attribution::report_missing_package_member::<InferenceWalk>(
            &mut ctx, at, receiver, name,
        );
        assert_eq!(ctx.in_progress.diagnostics.len(), usize::from(!found));
    }
    let diagnostic = &ctx.in_progress.diagnostics[0];
    assert_eq!(
        diagnostic.kind,
        vlie_diagnostics::DiagnosticKind::KUnresolvedReference
    );
    assert_eq!(diagnostic.args[0], "missing");
}

#[test]
fn coverage_more_captured_path_recovers_missing_type_and_preserves_declared_write() {
    use std::sync::Arc;
    use vlie_hir_queries::{NarrowTarget, Narrowing};
    use vlie_inference_context::context::LivePclaFrame;
    use vlie_name_resolution::ResolvedName;
    use vlie_type_model::Nullability;

    let (mut db, file) = TestDb::single_kotlin(
        "class Value\nfun use() { var x: Value? = null; class Nested { fun access() { x; x = null } }; Nested() }",
    );
    db.seal_workspace();
    let outer = context(&db, file, 1);
    let binding = outer
        .bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name == "x").then_some(id))
        .expect("outer binding");
    let nested = vlie_hir_queries::file_functions(outer.db, file)
        .into_iter()
        .find(|func| {
            vlie_hir_queries::function_body(outer.db, *func)
                .body
                .exprs
                .iter()
                .any(|(_, e)| matches!(e, Expr::Path(path) if path.segments[0] == "x"))
        })
        .expect("nested body");
    let mut ctx = vlie_test_mocks::inference::context_for_function(outer.db, file, nested);
    let class = nested.inner_class(ctx.db).expect("local class");
    let paths: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| {
            matches!(e, Expr::Path(path) if path.segments[0] == "x").then_some(id)
        })
        .collect();
    assert_eq!(paths.len(), 2);
    let read = *paths
        .iter()
        .find(|&&id| !ctx.is_assignment_target(id))
        .expect("read");
    let write = *paths
        .iter()
        .find(|&&id| ctx.is_assignment_target(id))
        .expect("write");
    let name = ResolvedName::Captured {
        owner: outer.func,
        binding,
    };
    let ty = nominal(&ctx, "Value").with_top_nullability(ctx.db, Nullability::Nullable);
    ctx.live_pcla_ancestors.insert(
        outer.func,
        Arc::new(LivePclaFrame {
            bindings: Default::default(),
            receivers: Default::default(),
            class,
            facts: Default::default(),
            aliases: Default::default(),
            implicit_params: None,
        }),
    );
    assert_eq!(
        path_and_field_attribution::infer_path::<InferenceWalk>(&mut ctx, read, &["x".into()]),
        ctx.error_ty()
    );
    assert_eq!(ctx.in_progress.path_resolutions.get(read), Some(&name));
    ctx.live_pcla_ancestors.insert(
        outer.func,
        Arc::new(LivePclaFrame {
            bindings: [(binding, ty)].into_iter().collect(),
            receivers: Default::default(),
            class,
            facts: Default::default(),
            aliases: Default::default(),
            implicit_params: None,
        }),
    );
    assert_eq!(
        path_and_field_attribution::infer_path::<InferenceWalk>(&mut ctx, read, &["x".into()]),
        InferTy::Resolved(ty)
    );
    ctx.refinements.narrow_target(
        &NarrowTarget::Captured {
            owner: outer.func,
            binding,
        },
        Narrowing::NotNull,
    );
    assert_eq!(
        path_and_field_attribution::infer_path::<InferenceWalk>(&mut ctx, write, &["x".into()]),
        InferTy::Resolved(ty)
    );
    assert_eq!(ctx.in_progress.path_resolutions.get(write), Some(&name));
    assert!(!ctx.smart_casts.contains(&write));
    assert!(ctx.in_progress.diagnostics.is_empty());
}
