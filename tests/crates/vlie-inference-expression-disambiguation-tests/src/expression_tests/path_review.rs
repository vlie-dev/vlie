// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::{collections::BTreeMap, sync::Arc};

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{Expr, NarrowTarget, Narrowing, ParameterlessLambda};
use vlie_inference_candidate_mapping::{property_assignment_types, setter_access};
use vlie_inference_context::{context::CallContractNarrowings, state::ImplicitIt};
use vlie_inference_expression_disambiguation::{
    extension_property_attribution, path_and_field_attribution,
};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{Compilation, CompilationId, FileCompilations, KotlincOptions};
use vlie_test_mocks::{InferenceWalk, TestDb};
use vlie_type_model::{InferTy, Nullability, PrimitiveType};

use super::{context, expression, nominal};

#[test]
fn review_bare_extension_setter_respects_api_version_in_assignment_lookup() {
    for (api, available) in [("2.0", false), ("2.1", true)] {
        let (mut db, file) = TestDb::single_kotlin(
            "class Receiver\n@set:kotlin.SinceKotlin(\"2.1\") var Receiver.item: Int get() = 0; set(value) {}\nfun Receiver.use() { item; item = 1 }",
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
        let paths: Vec<_> = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .filter_map(|(id, e)| {
                matches!(e, Expr::Path(path) if path.segments[0] == "item").then_some(id)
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
        let int = InferTy::Resolved(ctx.value_type(PrimitiveType::Int));
        assert_eq!(
            path_and_field_attribution::infer_path::<InferenceWalk>(
                &mut ctx,
                read,
                &["item".into()]
            ),
            int
        );
        let member = ctx
            .in_progress
            .path_resolutions
            .get(read)
            .cloned()
            .expect("resolved getter");
        assert!(matches!(
            member,
            ResolvedName::Extension { .. } | ResolvedName::Member { .. }
        ));
        assert!(ctx.in_progress.diagnostics.is_empty());

        let actual = path_and_field_attribution::infer_path::<InferenceWalk>(
            &mut ctx,
            write,
            &["item".into()],
        );
        let expected = property_assignment_types::assigned_type::<InferenceWalk>(&mut ctx, write);
        setter_access::check(&mut ctx, write, setter_access::Write::Assign);
        if available {
            assert_eq!(actual, int);
            assert_eq!(expected, int);
            assert_eq!(ctx.in_progress.path_resolutions.get(write), Some(&member));
            assert!(ctx.in_progress.diagnostics.is_empty());
        } else {
            assert_eq!(actual, ctx.error_ty());
            assert!(matches!(expected, InferTy::Var(_)));
            assert_eq!(
                ctx.in_progress.path_resolutions.get(write),
                Some(&ResolvedName::Error)
            );
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            let diagnostic = &ctx.in_progress.diagnostics[0];
            assert_eq!(diagnostic.kind, DiagnosticKind::KUnresolvedReference);
            assert_eq!(diagnostic.range, ctx.expr_diagnostic_range(write));
            assert_eq!(diagnostic.args[0], "item");
        }
    }
}

#[test]
fn review_implicit_it_path_hides_outer_local_and_preserves_narrowing() {
    let (mut db, file) = TestDb::single_kotlin("class A\nclass B\nfun use(it: B) { outer { it } }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 2);
    let param = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name == "it").then_some(id))
        .expect("outer parameter");
    let expr = expression(
        &ctx,
        |e| matches!(e, Expr::Path(p) if p.segments[0] == "it"),
    );
    let lambda = expression(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let plain = nominal(&ctx, "A");
    let nullable = plain.with_top_nullability(ctx.db, Nullability::Nullable);
    let other = nominal(&ctx, "B");
    ctx.binding_types.insert(param, InferTy::Resolved(other));
    let lambda_site = ParameterlessLambda::Own(lambda);
    ctx.implicit_its.insert(
        lambda,
        Some(ImplicitIt {
            lambda: lambda_site,
            ty: Some(nullable),
        }),
    );
    assert_eq!(
        path_and_field_attribution::infer_path::<InferenceWalk>(&mut ctx, expr, &["it".into()]),
        InferTy::Resolved(nullable)
    );
    assert!(!ctx.smart_casts.contains(&expr));
    assert!(ctx.in_progress.path_resolutions.get(expr).is_none());
    ctx.record_lowering_facts = true;
    ctx.refinements
        .narrow_target(&NarrowTarget::ImplicitIt(lambda_site), Narrowing::NotNull);
    assert_eq!(
        path_and_field_attribution::infer_path::<InferenceWalk>(&mut ctx, expr, &["it".into()]),
        InferTy::Resolved(plain)
    );
    assert!(ctx.smart_casts.contains(&expr));
    assert_eq!(
        ctx.smart_cast_declared_types.get(&expr),
        Some(&(nullable, plain))
    );
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn review_implicit_it_path_respects_inner_shadowing() {
    let (mut db, file) =
        TestDb::single_kotlin("class A\nclass B\nfun use() { outer { val it: B = B(); it } }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 2);
    let local = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name == "it").then_some(id))
        .expect("inner local");
    let expr = expression(
        &ctx,
        |e| matches!(e, Expr::Path(p) if p.segments[0] == "it"),
    );
    let lambda = expression(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let a = nominal(&ctx, "A");
    let b = nominal(&ctx, "B");
    ctx.binding_types.insert(local, InferTy::Resolved(b));
    ctx.implicit_its.insert(
        lambda,
        Some(ImplicitIt {
            lambda: ParameterlessLambda::Own(lambda),
            ty: Some(a),
        }),
    );
    assert_eq!(
        path_and_field_attribution::infer_path::<InferenceWalk>(&mut ctx, expr, &["it".into()]),
        InferTy::Resolved(b)
    );
    assert_eq!(
        ctx.in_progress.path_resolutions.get(expr),
        Some(&ResolvedName::Local(local))
    );
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn review_unknown_implicit_it_target_suppresses_only_implicit_parameter_diagnostic() {
    let (mut db, file) = TestDb::single_kotlin("fun use() { outer { it; missing } }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let lambda = expression(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let it = expression(
        &ctx,
        |e| matches!(e, Expr::Path(p) if p.segments[0] == "it"),
    );
    let missing = expression(
        &ctx,
        |e| matches!(e, Expr::Path(p) if p.segments[0] == "missing"),
    );
    ctx.implicit_its.insert(
        lambda,
        Some(ImplicitIt {
            lambda: ParameterlessLambda::Own(lambda),
            ty: None,
        }),
    );
    assert_eq!(
        path_and_field_attribution::infer_path::<InferenceWalk>(&mut ctx, it, &["it".into()]),
        ctx.error_ty()
    );
    assert_eq!(
        ctx.in_progress.path_resolutions.get(it),
        Some(&ResolvedName::Error)
    );
    assert!(ctx.in_progress.diagnostics.is_empty());
    assert_eq!(
        path_and_field_attribution::infer_path::<InferenceWalk>(
            &mut ctx,
            missing,
            &["missing".into()]
        ),
        ctx.error_ty()
    );
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KUnresolvedReference
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.expr_diagnostic_range(missing)
    );
}

#[test]
fn review_extension_getter_contract_narrows_receiver_only_on_read() {
    let (mut db, file) = TestDb::single_kotlin(
        r#"
        import kotlin.contracts.*
        open class Base
        class Sub : Base()
        @OptIn(ExperimentalContracts::class)
        var Base.isSub: Boolean
            get() {
                contract { returns(true) implies (this@isSub is Sub) }
                return this is Sub
            }
            set(value) {}
        fun use(base: Base) {
            base.isSub
            base.isSub = true
        }
    "#,
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 3);
    let base_ty = nominal(&ctx, "Base");
    let sub_ty = nominal(&ctx, "Sub");
    let boolean = InferTy::Resolved(ctx.value_type(PrimitiveType::Boolean));
    let binding = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name == "base").then_some(id))
        .expect("receiver binding");
    let target = NarrowTarget::Local(binding);
    ctx.binding_types
        .insert(binding, InferTy::Resolved(base_ty));
    let accesses: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::FieldAccess { receiver, name } if name == "isSub" => Some((id, *receiver)),
            _ => None,
        })
        .collect();
    assert_eq!(accesses.len(), 2);
    let (read, read_receiver) = *accesses
        .iter()
        .find(|(id, _)| !ctx.is_assignment_target(*id))
        .expect("read");
    let (write, write_receiver) = *accesses
        .iter()
        .find(|(id, _)| ctx.is_assignment_target(*id))
        .expect("write");
    let owner = vlie_declaration_index::source_facade(ctx.db, file).expect("property facade");
    let member_index = ctx
        .type_decl(owner)
        .members(ctx.db)
        .iter()
        .find(|m| m.name.as_str() == "isSub")
        .expect("extension property")
        .member_index;
    ctx.in_progress
        .record_expr(read_receiver, InferTy::Resolved(base_ty));
    assert_eq!(
        extension_property_attribution::infer_access::<InferenceWalk>(
            &mut ctx,
            read,
            read_receiver,
            base_ty,
            "isSub"
        ),
        Some(boolean.clone())
    );
    assert_eq!(
        ctx.in_progress.field_resolutions.get(read),
        Some(&Some((owner, member_index)))
    );
    let facts = ctx
        .call_contract_narrowings
        .get(&read)
        .expect("getter contract");
    assert_eq!(facts.on_true, [(target.clone(), Narrowing::IsType(sub_ty))]);
    assert!(facts.on_false.is_empty());
    assert!(!ctx.refinements.has_narrowing(&target));
    ctx.in_progress
        .record_expr(write_receiver, InferTy::Resolved(base_ty));
    ctx.call_contract_narrowings.insert(
        write,
        CallContractNarrowings {
            on_true: vec![(target.clone(), Narrowing::IsType(sub_ty))],
            ..CallContractNarrowings::default()
        },
    );
    assert_eq!(
        extension_property_attribution::infer_access::<InferenceWalk>(
            &mut ctx,
            write,
            write_receiver,
            base_ty,
            "isSub"
        ),
        Some(boolean)
    );
    assert_eq!(
        ctx.in_progress.field_resolutions.get(write),
        Some(&Some((owner, member_index)))
    );
    assert!(!ctx.call_contract_narrowings.contains_key(&write));
    assert!(!ctx.refinements.has_narrowing(&target));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn review_bare_extension_write_uses_available_broader_receiver() {
    let (mut db, file) = TestDb::single_kotlin(
        r#"
        open class Base
        class Receiver : Base()
        var Base.item: Boolean
            get() = false
            set(value) {}
        @set:kotlin.SinceKotlin("2.1")
        var Receiver.item: Int
            get() = 0
            set(value) {}
        fun Receiver.use() { item = true }
    "#,
    );
    db.seal_workspace();
    let id = CompilationId {
        module: "fixture".into(),
        name: "main".into(),
    };
    let table = FileCompilations::new(
        db.db(),
        BTreeMap::from([(file.file_id(db.db()), id.clone())]),
        BTreeMap::from([(
            id,
            Compilation {
                kotlinc: Some(Arc::new(KotlincOptions::parse(
                    &["-api-version=2.0".into()],
                ))),
                ..Compilation::default()
            },
        )]),
    );
    db.db_mut().set_file_compilations(table);
    let mut ctx = context(&db, file, 4);
    let write = expression(
        &ctx,
        |e| matches!(e, Expr::Path(p) if p.segments[0] == "item"),
    );
    assert!(ctx.is_assignment_target(write));
    let boolean = InferTy::Resolved(ctx.value_type(PrimitiveType::Boolean));
    assert_eq!(
        path_and_field_attribution::infer_path::<InferenceWalk>(&mut ctx, write, &["item".into()]),
        boolean
    );
    // These declarations share the facade and name, but only the broader
    // receiver's property is writable and its value type is Boolean.
    let selected = ctx
        .in_progress
        .path_resolutions
        .get(write)
        .cloned()
        .expect("broader setter");
    let (ResolvedName::Extension {
        receiver: owner,
        member_index,
    }
    | ResolvedName::Member {
        owner,
        member_index,
    }) = selected
    else {
        panic!("selected property")
    };
    assert!(vlie_name_resolution::is_kotlin_member_available(
        ctx.db,
        owner,
        member_index,
        ctx.file,
        vlie_declaration_index::KotlinApiUseSite::Write
    ));
    assert_eq!(
        property_assignment_types::assigned_type::<InferenceWalk>(&mut ctx, write),
        boolean
    );
    assert_eq!(ctx.in_progress.path_resolutions.get(write), Some(&selected));
    setter_access::check(&mut ctx, write, setter_access::Write::Assign);
    assert!(ctx.in_progress.diagnostics.is_empty());
}
