// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn selection_prefers_unadapted_then_fewer_defaults() {
    let (mut db, file) = TestDb::single_kotlin(
        r#"
class C
fun pick(a:C,b:C=a): C = a
fun pick(a:C): C = a
fun defaults(a:C,b:C=a,c:C=a): C = a
fun defaults(a:C,b:C=a): C = a
fun use() { ::pick; ::defaults }
"#,
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 5);
    let c = nominal(&ctx, "C");
    let target = function(&ctx, None, &[c], c, false);
    let facade = vlie_declaration_index::source_facade(ctx.db, file).expect("fixture facade");
    for (name, index, adapted, expected_fit) in [
        ("pick", 2, false, CallableRefFit::Direct(target)),
        ("defaults", 4, true, CallableRefFit::Adapted(target)),
    ] {
        assert_eq!(fit(&ctx, name, target), expected_fit);
        assert_eq!(
            typed_reference(&mut ctx, name, target),
            InferTy::Resolved(target)
        );
        let at = reference(&ctx, name);
        assert_eq!(
            ctx.in_progress.method_ref_resolutions.get(at),
            Some(&Some((facade, index))),
            "{name}"
        );
        assert_eq!(
            ctx.kotlin_callable_refs
                .get(&at)
                .expect("reference facts")
                .adapted,
            adapted
        );
    }
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn selection_prioritizes_direct_extension_then_member_before_default_count() {
    let (mut db, file) = TestDb::single_kotlin(
        r#"
class C
class R {
    fun direct(a:C,b:C=a): C = a
    fun tied(a:C): C = a
    fun adapted(a:C,b:C=a,c:C=a): C = a
}
fun R.direct(a:C): C = a
fun R.tied(a:C): C = a
fun R.adapted(a:C,b:C=a): C = a
fun use(r:R) { r::direct; r::tied; r::adapted }
"#,
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 5);
    let c = nominal(&ctx, "C");
    let r = nominal(&ctx, "R");
    let owner = class(&ctx, "R");
    let facade = vlie_declaration_index::source_facade(ctx.db, file).expect("fixture facade");
    let target = function(&ctx, None, &[c], c, false);
    for (name, expected_owner, adapted, value_params) in [
        ("direct", facade, false, 1),
        ("tied", owner, false, 1),
        ("adapted", owner, true, 3),
    ] {
        seed_reference_receiver(&mut ctx, name, r, None);
        let reached = vlie_inference_expression_disambiguation::qualified_call_candidates::extensions_in_scope(&ctx, reference(&ctx, name), name, r);
        assert_eq!(reached.len(), 1, "competing extension {name}");
        assert_eq!(
            fit(&ctx, name, target),
            if adapted {
                CallableRefFit::Adapted(target)
            } else {
                CallableRefFit::Direct(target)
            }
        );
        assert_eq!(
            typed_reference(&mut ctx, name, target),
            InferTy::Resolved(target)
        );
        let at = reference(&ctx, name);
        let (selected_owner, index) = ctx
            .in_progress
            .method_ref_resolutions
            .get(at)
            .and_then(|resolved| *resolved)
            .expect("selected declaration");
        assert_eq!(selected_owner, expected_owner, "{name}");
        let decl = ctx.type_decl(selected_owner);
        let member = decl.member(ctx.db, index).expect("selected member");
        assert_eq!(member.name.as_str(), name);
        if expected_owner == owner {
            let vlie_declaration_types::MemberDeclKind::Method { params, .. } = member.kind else {
                panic!("selected method")
            };
            assert_eq!(params.len(), value_params, "{name}");
        } else {
            assert_eq!(index, 2, "direct extension's source item");
        }
        assert_eq!(
            ctx.kotlin_callable_refs
                .get(&at)
                .expect("reference facts")
                .adapted,
            adapted,
            "{name}"
        );
    }
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn selection_prefers_the_more_specific_parameter() {
    let (mut db, file) = TestDb::single_kotlin(
        "open class Base\nclass Sub: Base()\nfun pick(x:Base): Base = x\nfun pick(x:Sub): Sub = x\nfun use() { ::pick }",
    );
    db.seal_workspace();
    let ctx = context(&db, file, 4);
    let base = nominal(&ctx, "Base");
    let sub = nominal(&ctx, "Sub");
    let at = function(&ctx, None, &[sub], base, false);
    assert_eq!(
        fit(&ctx, "pick", at),
        CallableRefFit::Direct(function(&ctx, None, &[sub], sub, false))
    );
}

#[test]
fn unqualified_callable_candidates_keep_declared_overloads() {
    let (mut db, file) = TestDb::single_kotlin(
        "class A\nclass B\nfun pick(a:A): A = a\nfun pick(b:B): B = b\nfun use() { ::pick; ::missing }",
    );
    db.seal_workspace();
    let ctx = context(&db, file, 4);
    let at = reference(&ctx, "pick");
    assert!(callable_ref_mod::is_judgeable::<InferenceWalk>(&ctx, at));
    for name in ["A", "B"] {
        let ty = nominal(&ctx, name);
        let target = function(&ctx, None, &[ty], ty, false);
        assert_eq!(fit(&ctx, "pick", target), CallableRefFit::Direct(target));
    }
    assert!(!callable_ref_mod::is_judgeable::<InferenceWalk>(
        &ctx,
        reference(&ctx, "missing")
    ));
}

#[test]
fn reference_fit_proves_mismatch_only_with_complete_candidates() {
    let (mut db, file) = TestDb::single_kotlin(
        "class A\nclass B\nfun pick(a:A): A = a\nfun use() { ::pick; ::unknown; 1 }",
    );
    db.seal_workspace();
    let ctx = context(&db, file, 3);
    let a = nominal(&ctx, "A");
    let b = nominal(&ctx, "B");
    let pick = expression(
        &ctx,
        |e| matches!(e, Expr::MethodRef { method_name, .. } if method_name == "pick"),
    );
    let unknown = expression(
        &ctx,
        |e| matches!(e, Expr::MethodRef { method_name, .. } if method_name == "unknown"),
    );
    let target = function(&ctx, None, &[a], a, false);
    assert_eq!(
        callable_ref_mod::check_against_target::<InferenceWalk>(&ctx, pick, target),
        CallableRefFit::Direct(target)
    );
    assert_eq!(
        callable_ref_mod::check_against_target::<InferenceWalk>(
            &ctx,
            pick,
            function(&ctx, None, &[b], a, false)
        ),
        CallableRefFit::Inapplicable
    );
    assert_eq!(
        callable_ref_mod::check_against_target::<InferenceWalk>(&ctx, unknown, target),
        CallableRefFit::Unknown
    );
    assert_eq!(
        callable_ref_mod::check_against_target::<InferenceWalk>(
            &ctx,
            pick,
            Type::new_error(ctx.db)
        ),
        CallableRefFit::Unknown
    );
    let literal = expression(&ctx, |e| matches!(e, Expr::Literal(_)));
    assert_eq!(
        callable_ref_mod::check_against_target::<InferenceWalk>(&ctx, literal, target),
        CallableRefFit::Unknown
    );
}

#[test]
fn reference_changes_replace_followed_member_with_new_signature() {
    let (mut db, file) = TestDb::single_kotlin(
        "class A\nclass B\nclass C { fun select(a:A): A = a }\nfun use(c:C) { c::select }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 3);
    let at = expression(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    let receiver = match &ctx.bwsm.body.exprs[at] {
        Expr::MethodRef {
            receiver: Some(receiver),
            ..
        } => *receiver,
        _ => panic!("bound reference expected"),
    };
    let c = nominal(&ctx, "C");
    ctx.in_progress.record_expr(receiver, InferTy::Resolved(c));
    let a = nominal(&ctx, "A");
    let old_target = function(&ctx, None, &[a], a, false);
    assert_eq!(
        typed_reference(&mut ctx, "select", old_target),
        InferTy::Resolved(old_target)
    );
    let old = ctx
        .in_progress
        .method_ref_resolutions
        .get(at)
        .and_then(|resolved| *resolved)
        .expect("member identity");
    let member = MemberId::new(old.0, old.1);
    let b = nominal(&ctx, "B");
    let mut changes = ChangedSignatures::default();
    changes.followed.insert(member);
    changes.overloads.push(NewOverload {
        member,
        name: Some("select".into()),
        renamed_from: None,
        parameters: vec![b],
        variadic: false,
        inherited: true,
        access_changes: false,
    });
    ctx.changed_signatures = Some(Arc::new(changes));
    let new_target = function(&ctx, None, &[b], a, false);
    assert_eq!(
        fit(&ctx, "select", old_target),
        CallableRefFit::Inapplicable
    );
    assert_eq!(
        fit(&ctx, "select", new_target),
        CallableRefFit::Direct(new_target)
    );
    assert_eq!(
        typed_reference(&mut ctx, "select", new_target),
        InferTy::Resolved(new_target)
    );
    assert_eq!(
        ctx.in_progress.method_ref_resolutions.get(at),
        Some(&Some(old))
    );
}

#[test]
fn callable_reference_finalize_retypes_arguments_with_selected_formal() {
    let (mut db, file) =
        TestDb::single_kotlin("class A\nfun read(a:A):A=a\nfun use(){ consume(::read, 1) }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 2);
    let at = expression(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    let literal = expression(&ctx, |e| matches!(e, Expr::Literal(_)));
    let a = nominal(&ctx, "A");
    let formal = function(&ctx, None, &[a], a, false);
    ctx.in_progress.record_expr(literal, InferTy::IntLiteral);
    callable_ref_mod::finalize_callable_ref_args::<InferenceWalk>(
        &mut ctx,
        &[formal],
        false,
        &[at, literal],
    );
    assert_eq!(ctx.expr_ty(at), InferTy::Resolved(formal));
    assert!(
        ctx.in_progress
            .method_ref_resolutions
            .get(at)
            .is_some_and(Option::is_some)
    );
    assert_eq!(ctx.expr_ty(literal), InferTy::IntLiteral);
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn callable_reference_reports_overload_ambiguity_and_inapplicability() {
    let (mut db, file) = TestDb::single_kotlin(
        "class A\nclass B\nclass C\nfun pick(a:A): A = a\nfun pick(b:B): B = b\nfun use() { ::pick; ::unknown }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 5);
    let c = nominal(&ctx, "C");
    let target = function(&ctx, None, &[c], c, false);
    assert!(
        matches!(typed_reference(&mut ctx, "pick", target), InferTy::Resolved(t) if t.has_error(ctx.db))
    );
    assert_eq!(
        ctx.in_progress
            .diagnostics
            .last()
            .expect("inapplicability")
            .kind,
        DiagnosticKind::KInapplicableCandidate
    );
    assert!(
        matches!(typed_reference(&mut ctx, "unknown", target), InferTy::Resolved(t) if t.has_error(ctx.db))
    );
    assert_eq!(
        ctx.in_progress
            .diagnostics
            .last()
            .expect("unresolved reference")
            .kind,
        DiagnosticKind::KUnresolvedReference
    );

    let (mut db, file) = TestDb::single_kotlin(
        "interface Left\ninterface Right\nclass Both: Left, Right\nfun pick(a:Left): Both = Both()\nfun pick(a:Right): Both = Both()\nfun use() { ::pick }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 5);
    let both = nominal(&ctx, "Both");
    let target = function(&ctx, None, &[both], both, false);
    assert!(
        matches!(typed_reference(&mut ctx, "pick", target), InferTy::Resolved(t) if t.has_error(ctx.db))
    );
    let diagnostic = ctx.in_progress.diagnostics.last().expect("ambiguity");
    assert_eq!(
        diagnostic.kind,
        DiagnosticKind::KOverloadResolutionAmbiguity
    );
    assert_eq!(
        diagnostic.range,
        ctx.expr_diagnostic_range(reference(&ctx, "pick"))
    );
}

#[test]
fn coverage_callable_reference_unresolved_input_defers_specificity_and_non_callable_targets() {
    let (mut db, file) = TestDb::single_kotlin(
        "open class Base\nclass Sub: Base()\nclass Other\nclass Generic<T>\nfun choose(a:Base): Base=a\nfun choose(a:Sub): Sub=a\nfun use() { ::choose; 0 }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 6);
    let base = nominal(&ctx, "Base");
    let sub = nominal(&ctx, "Sub");
    let other = nominal(&ctx, "Other");
    let open = Type::new(
        ctx.db,
        TypeKind::TypeParam {
            owner: class(&ctx, "Generic"),
            index: 0,
        },
        Nullability::NotNull,
    );
    let target = function(&ctx, None, &[open], base, false);
    assert_eq!(fit(&ctx, "choose", target), CallableRefFit::Unknown);
    let concrete = function(&ctx, None, &[sub], base, false);
    assert_eq!(
        fit(&ctx, "choose", concrete),
        CallableRefFit::Direct(function(&ctx, None, &[sub], sub, false))
    );
    for non_callable in [
        ctx.value_type(PrimitiveType::Int),
        other,
        Type::new(ctx.db, TypeKind::Array(base), Nullability::NotNull),
    ] {
        assert_eq!(
            fit(&ctx, "choose", non_callable),
            CallableRefFit::Inapplicable
        );
    }
    let literal = expression(&ctx, |e| matches!(e, Expr::Literal(_)));
    assert!(!callable_ref_mod::is_judgeable::<InferenceWalk>(
        &ctx, literal
    ));
    let inputs = Expected::CallbackInputs(Arc::new(CallbackInputs {
        receiver: None,
        params: Box::new([other]),
        suspend: false,
    }));
    assert!(
        matches!(infer_reference(&mut ctx, "choose", inputs), InferTy::Resolved(t) if t.has_error(ctx.db))
    );
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn coverage_finalization_leaves_unusable_formals_and_unresolved_references_unchanged() {
    let (mut db, file) = TestDb::single_kotlin(
        "class Value\nfun chosen(): Value=Value()\nfun use() { ::chosen; ::missing }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 2);
    let chosen = reference(&ctx, "chosen");
    let missing = reference(&ctx, "missing");
    let value = nominal(&ctx, "Value");
    let valid = function(&ctx, None, &[], value, false);
    let before = ctx.expr_ty(chosen);
    for params in [vec![], vec![value], vec![Type::new_error(ctx.db)]] {
        callable_ref_mod::finalize_callable_ref_args::<InferenceWalk>(
            &mut ctx,
            &params,
            false,
            &[chosen],
        );
        assert_eq!(ctx.expr_ty(chosen), before);
        assert!(ctx.in_progress.method_ref_resolutions.get(chosen).is_none());
    }
    ctx.in_progress
        .record_expr(missing, InferTy::Resolved(value));
    callable_ref_mod::finalize_callable_ref_args::<InferenceWalk>(
        &mut ctx,
        &[valid],
        false,
        &[missing],
    );
    assert_eq!(ctx.expr_ty(missing), InferTy::Resolved(value));
    assert!(
        ctx.in_progress
            .method_ref_resolutions
            .get(missing)
            .is_none()
    );
    callable_ref_mod::finalize_callable_ref_args::<InferenceWalk>(
        &mut ctx,
        &[valid],
        true,
        &[chosen],
    );
    assert_eq!(ctx.expr_ty(chosen), InferTy::Resolved(valid));
    let selected = ctx.in_progress.method_ref_resolutions.get(chosen).copied();
    assert!(selected.is_some_and(|entry| entry.is_some()));
    callable_ref_mod::finalize_callable_ref_args::<InferenceWalk>(
        &mut ctx,
        &[valid],
        false,
        &[chosen],
    );
    assert_eq!(
        ctx.in_progress.method_ref_resolutions.get(chosen).copied(),
        selected
    );
    assert_eq!(ctx.expr_ty(chosen), InferTy::Resolved(valid));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn coverage_reference_changes_collect_renamed_overloads_and_keep_unrelated_ones() {
    let (mut db, file) = TestDb::single_kotlin(
        r#"
class A
class B
class C {
    fun old(x:A): A=x
    fun renamed(x:B): B=x
    fun untouched(x:B): B=x
}
fun use(c:C) { c::old; c::untouched }
"#,
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 3);
    let c = nominal(&ctx, "C");
    for name in ["old", "untouched"] {
        seed_reference_receiver(&mut ctx, name, c, None);
    }
    let a = nominal(&ctx, "A");
    let b = nominal(&ctx, "B");
    let old_sig = function(&ctx, None, &[a], a, false);
    let retained_sig = function(&ctx, None, &[b], b, false);
    let new_sig = function(&ctx, None, &[b], a, false);
    assert_eq!(
        typed_reference(&mut ctx, "old", old_sig),
        InferTy::Resolved(old_sig)
    );
    let at = reference(&ctx, "old");
    let (owner, index) = ctx
        .in_progress
        .method_ref_resolutions
        .get(at)
        .and_then(|resolved| *resolved)
        .expect("member identity");
    let member = MemberId::new(owner, index);
    let mut changes = ChangedSignatures::default();
    changes.followed.insert(member);
    changes.overloads.push(NewOverload {
        member,
        name: Some("renamed".into()),
        renamed_from: Some("old".into()),
        parameters: vec![b],
        variadic: false,
        inherited: true,
        access_changes: false,
    });
    ctx.changed_signatures = Some(Arc::new(changes));
    assert_eq!(fit(&ctx, "old", old_sig), CallableRefFit::Inapplicable);
    assert_eq!(
        fit(&ctx, "old", retained_sig),
        CallableRefFit::Direct(retained_sig)
    );
    assert_eq!(
        typed_reference(&mut ctx, "old", retained_sig),
        InferTy::Resolved(retained_sig)
    );
    let (new_owner, new_index) = ctx
        .in_progress
        .method_ref_resolutions
        .get(at)
        .and_then(|resolved| *resolved)
        .expect("renamed existing declaration");
    assert_eq!(new_owner, owner);
    assert_ne!(new_index, index);
    assert_eq!(
        ctx.type_decl(new_owner)
            .member(ctx.db, new_index)
            .expect("renamed member")
            .name
            .as_str(),
        "renamed"
    );
    assert_eq!(fit(&ctx, "old", new_sig), CallableRefFit::Direct(new_sig));
    assert_eq!(
        typed_reference(&mut ctx, "old", new_sig),
        InferTy::Resolved(new_sig)
    );
    assert_eq!(
        ctx.in_progress.method_ref_resolutions.get(at),
        Some(&Some((owner, index)))
    );
    assert_eq!(
        fit(&ctx, "untouched", retained_sig),
        CallableRefFit::Direct(retained_sig)
    );
    assert_eq!(
        fit(&ctx, "untouched", new_sig),
        CallableRefFit::Inapplicable
    );
}

#[test]
fn coverage_changed_constructor_keeps_constructed_class_and_replaces_parameters() {
    let (mut db, file) = TestDb::single_kotlin(
        "class A\nclass B\nclass Construct(val x:A)\nfun use() { ::Construct }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 3);
    let a = nominal(&ctx, "A");
    let b = nominal(&ctx, "B");
    let constructed = nominal(&ctx, "Construct");
    let old = function(&ctx, None, &[a], constructed, false);
    let new = function(&ctx, None, &[b], constructed, false);
    let at = reference(&ctx, "Construct");
    assert_eq!(
        typed_reference(&mut ctx, "Construct", old),
        InferTy::Resolved(old)
    );
    let (owner, index) = ctx
        .in_progress
        .method_ref_resolutions
        .get(at)
        .and_then(|resolved| *resolved)
        .expect("explicit constructor");
    let member = MemberId::new(owner, index);
    let mut changes = ChangedSignatures::default();
    changes.followed.insert(member);
    changes.overloads.push(NewOverload {
        member,
        name: None,
        renamed_from: None,
        parameters: vec![b],
        variadic: false,
        inherited: false,
        access_changes: false,
    });
    ctx.changed_signatures = Some(Arc::new(changes));
    assert_eq!(fit(&ctx, "Construct", old), CallableRefFit::Inapplicable);
    assert_eq!(fit(&ctx, "Construct", new), CallableRefFit::Direct(new));
    assert_eq!(
        typed_reference(&mut ctx, "Construct", new),
        InferTy::Resolved(new)
    );
    assert_eq!(
        ctx.in_progress.method_ref_resolutions.get(at),
        Some(&Some((owner, index)))
    );
}
