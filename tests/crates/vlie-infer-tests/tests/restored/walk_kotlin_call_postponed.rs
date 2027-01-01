// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/kotlin_call/postponed.rs`.

    use rowan::{TextRange, TextSize};
    use smol_str::SmolStr;
    use vlie_diagnostics::{Diagnostic, DiagnosticKind};
    use vlie_def::InvocationKind;
    use vlie_hir::{Expr, SchemaSources, Stmt, TypeName};
    use vlie_resolve::ResolvedName;
    use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
    use vlie_types::{InferTy, Nullability, Type, TypeKind};

    use crate::infer_compat::walk::kotlin_call::postponed::{SavedCallState, clear_call_state, suspend_kotlin_call};
    use crate::infer_compat::context::{
        CallContractNarrowings, CallableRefMeta, DeferredLambda, InferenceContext, Invocation,
        KotlinInvocationFact, PendingLocalSmartcast, SmartcastDemand, UnstableSmartcast,
        UnstableTypeTest,
    };
    use crate::infer_compat::refinements::{LocalRead, NarrowTarget, Narrowing};
    use crate::infer_compat::walk::call::post_call_args;

    #[test]
    fn rejected_suspend_kotlin_call_restores_all_state_without_trace() {
        let mut db = TestDb::new();
        let (sf, file_id) = db.add_kotlin(
            "import kotlin.contracts.contract
             class Box<T>
             class Holder(var prop: String?)
             class Host {
                 private fun sink(b: Box<Int>, cb: () -> Unit) = 1
             }
             fun <T> makeBox(): Box<T> = null!!
             fun checkNotNullStr(s: String?) {
                 contract {
                     returns() implies (s != null)
                 }
             }
             fun test(host: Host, h: Holder, s: String?) {
                 host.sink(makeBox()) { h.prop = null }
                 checkNotNullStr(s)
             }",
        );
        db.seal_workspace();
        let db = db.db();
        let imports = vlie_resolve::file_import_map(db, sf);
        let (func, body) = vlie_hir::file_functions(db, sf)
            .into_iter()
            .find_map(|f| {
                let body = vlie_hir::function_body(db, f);
                let has_sink = body.body.exprs.iter().any(
                    |(_, e)| matches!(e, Expr::Call { method_name, .. } if method_name == "sink"),
                );
                has_sink.then_some((f, body))
            })
            .expect("test function");

        let (sink_call, host_expr, make_box_call) = body
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| match e {
                Expr::Call {
                    receiver: Some(host_expr),
                    method_name,
                    args,
                    ..
                } if method_name == "sink" => Some((id, *host_expr, args[0])),
                _ => None,
            })
            .expect("sink call");
        let (contract_call, s_arg_expr) = body
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| match e {
                Expr::Call {
                    method_name, args, ..
                } if method_name == "checkNotNullStr" => Some((id, args[0])),
                _ => None,
            })
            .expect("contract call");
        let h_binding = body
            .body
            .bindings
            .iter()
            .find_map(|(id, b)| (b.name == "h").then_some(id))
            .expect("h binding");
        let s_binding = body
            .body
            .bindings
            .iter()
            .find_map(|(id, b)| (b.name == "s").then_some(id))
            .expect("s binding");

        let mut ctx = InferenceContext::new(db, func, body, imports);
        let host_tid = vlie_def::resolve_type_id_from(db, file_id, "", "Host").expect("Host type");
        let host_ty = Type::new(
            db,
            TypeKind::Applied {
                base: host_tid,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let nullable_string = crate::infer_compat::kotlin_view::builtin(db, ctx.view, "String").or_null(db);
        ctx.in_progress
            .record_expr(host_expr, InferTy::Resolved(host_ty));
        ctx.in_progress
            .record_expr(s_arg_expr, InferTy::Resolved(nullable_string));

        // Attribute `makeBox()` as a nested generic argument so it sits in
        // `ctx.nested_calls` waiting for the enclosing call.
        post_call_args(&mut ctx, make_box_call);
        assert!(
            ctx.nested_calls.contains_key(&make_box_call),
            "makeBox() must populate ctx.nested_calls before the speculative trial"
        );

        // Seed a flow narrowing that the escaping lambda `{ h.prop = null }`
        // invalidates during `post_call_args(sink_call)`.
        let h_prop = NarrowTarget::qualified(
            NarrowTarget::Local(h_binding),
            [SmolStr::new_static("prop")],
        );
        let s_target = NarrowTarget::Local(s_binding);
        ctx.refinements.narrow_target(&h_prop, Narrowing::NotNull);
        assert!(ctx.refinements.has_narrowing(&h_prop));
        assert!(!ctx.refinements.has_narrowing(&s_target));

        let make_box_ty_before = ctx.in_progress.expr_tys.get(make_box_call).cloned();
        let nested_before = ctx.nested_calls.len();
        let diag_before = ctx.in_progress.diagnostics.len();
        let reads_before = ctx.implicit_returns_read_snapshot();

        // Real rejected suspension on `host.sink(makeBox()) { h.prop = null }`:
        // `Host.sink` is non-generic, private, has an omitted return type,
        // completes `makeBox()`, and has an escaping callback writing `h.prop`.
        assert!(!suspend_kotlin_call::<vlie_infer::drive::WorklistWalk>(&mut ctx, sink_call));
        assert!(ctx.in_progress.expr_tys.get(sink_call).is_none());
        assert_eq!(
            ctx.in_progress.expr_tys.get(make_box_call),
            make_box_ty_before.as_ref()
        );
        assert!(ctx.in_progress.call_resolutions.get(sink_call).is_none());
        assert!(
            !ctx.in_progress
                .method_type_args
                .contains_key(&make_box_call)
        );
        assert!(ctx.nested_calls.contains_key(&make_box_call));
        assert_eq!(ctx.nested_calls.len(), nested_before);
        assert!(ctx.refinements.has_narrowing(&h_prop));
        assert_eq!(ctx.in_progress.diagnostics.len(), diag_before);
        assert_eq!(ctx.implicit_returns_read_snapshot(), reads_before);

        // Real rejected suspension on `checkNotNullStr(s)`: its return contract
        // narrows `s != null`, which must be completely rolled back.
        assert!(!suspend_kotlin_call::<vlie_infer::drive::WorklistWalk>(&mut ctx, contract_call));
        assert!(ctx.in_progress.expr_tys.get(contract_call).is_none());
        assert!(
            ctx.in_progress
                .call_resolutions
                .get(contract_call)
                .is_none()
        );
        assert!(
            ctx.in_progress
                .path_resolutions
                .get(contract_call)
                .is_none()
        );
        assert!(!ctx.refinements.has_narrowing(&s_target));
        assert!(ctx.refinements.has_narrowing(&h_prop));

        // Prove non-vacuity: running `post_call_args` without rollback mutates
        // expression types, `nested_calls`, `refinements` (both invalidation
        // and return contracts), `diagnostics`, and `implicit_returns_read`.
        post_call_args(&mut ctx, sink_call);
        assert!(ctx.in_progress.expr_tys.get(sink_call).is_some());
        assert!(!ctx.nested_calls.contains_key(&make_box_call));
        assert!(!ctx.refinements.has_narrowing(&h_prop));
        assert!(ctx.in_progress.diagnostics.len() > diag_before);
        assert!(ctx.implicit_returns_read_snapshot().len() > reads_before.len());

        post_call_args(&mut ctx, contract_call);
        assert!(ctx.refinements.has_narrowing(&s_target));
    }

    fn rejected_suspension_work(preceding_calls: usize) -> usize {
        use std::fmt::Write as _;

        let mut source = String::from("fun sink(a: Int): Int = a\nfun test(x: Int) {\n");
        for i in 0..preceding_calls {
            let _ = writeln!(source, "    val v{i} = sink(x)");
        }
        source.push_str("    sink(x)\n}\n");

        let mut db = TestDb::new();
        let (sf, file_id) = db.add_kotlin(&source);
        db.seal_workspace();
        let db = db.db();
        let imports = vlie_resolve::file_import_map(db, sf);
        let (func, body) = vlie_hir::file_functions(db, sf)
            .into_iter()
            .find_map(|f| {
                let body = vlie_hir::function_body(db, f);
                let has_sink = body.body.exprs.iter().any(
                    |(_, e)| matches!(e, Expr::Call { method_name, .. } if method_name == "sink"),
                );
                has_sink.then_some((f, body))
            })
            .expect("test function");

        let body_expr = body.body.body_expr.expect("body expr");
        let Expr::Block { stmts, tail, .. } = &body.body.exprs[body_expr] else {
            panic!("expected block body");
        };
        let target_call = tail.unwrap_or_else(|| {
            match body.body.stmts[*stmts.last().expect("trailing call statement")] {
                Stmt::Expr(expr) => expr,
                _ => panic!("expected trailing expression statement"),
            }
        });
        let Expr::Call { args, .. } = &body.body.exprs[target_call] else {
            panic!("expected trailing sink(x) call");
        };
        let target_arg = args[0];

        let mut ctx = InferenceContext::new(db, func, body, imports);
        let int_ty = InferTy::Resolved(crate::infer_compat::kotlin_view::builtin(db, ctx.view, "Int"));
        let dummy_resolved = ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 0,
        };

        // Pre-populate whole-body tables for every preceding expression outside
        // the 2-node target call so whole-body cloning would scale O(N).
        let all_exprs: Vec<_> = ctx.bwsm.body.exprs.iter().map(|(id, _)| id).collect();
        for expr in all_exprs {
            if expr == target_call || expr == target_arg {
                continue;
            }
            ctx.in_progress.record_expr(expr, int_ty.clone());
            ctx.in_progress.call_resolutions.insert(expr, None);
            ctx.in_progress
                .call_candidates
                .insert(expr, vec![dummy_resolved.clone()]);
            ctx.in_progress
                .path_resolutions
                .insert(expr, dummy_resolved.clone());
            ctx.smart_casts.insert(expr);
            ctx.targeted_calls.insert(expr);
            ctx.open_calls.insert(expr);
        }
        ctx.in_progress.record_expr(target_arg, int_ty.clone());

        ctx.speculative_rollback_entries = 0;
        let suspended = suspend_kotlin_call::<vlie_infer::drive::WorklistWalk>(&mut ctx, target_call);
        assert!(!suspended);
        assert!(ctx.in_progress.expr_tys.get(target_call).is_none());
        assert_eq!(ctx.in_progress.expr_tys.get(target_arg), Some(&int_ty));
        assert!(ctx.in_progress.expr_tys.iter().count() >= preceding_calls);
        ctx.speculative_rollback_entries
    }

    #[test]
    fn speculative_rollback_work_is_bounded_by_call_subtree() {
        let small = rejected_suspension_work(2);
        let large = rejected_suspension_work(50);
        assert!(small > 0, "counter must record real rollback work");
        assert!(
            large < 64,
            "expected subtree-bounded rollback work (< 64 entries) for 2-node call, got {large}"
        );
        assert_eq!(
            small, large,
            "rollback work for a 2-node call must be independent of preceding body size"
        );
    }

    #[test]
    fn saved_call_state_snapshot_and_restore_preserves_and_reverts_all_fields() {
        let mut db = TestDb::new();
        let (sf, file_id) = db.add_kotlin(
            "fun sink(a: Int): Int = a
             fun test(x: Int) {
                 val keep = 1
                 sink(x)
             }",
        );
        db.seal_workspace();
        let db = db.db();
        let imports = vlie_resolve::file_import_map(db, sf);
        let (func, body) = vlie_hir::file_functions(db, sf)
            .into_iter()
            .find_map(|f| {
                let body = vlie_hir::function_body(db, f);
                let has_sink = body.body.exprs.iter().any(
                    |(_, e)| matches!(e, Expr::Call { method_name, .. } if method_name == "sink"),
                );
                has_sink.then_some((f, body))
            })
            .expect("test function");

        let (call_expr, arg_expr) = body
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| match e {
                Expr::Call {
                    method_name, args, ..
                } if method_name == "sink" => Some((id, args[0])),
                _ => None,
            })
            .expect("sink(x) call");
        let sibling_expr = body
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| {
                (id != call_expr && id != arg_expr && matches!(e, Expr::Literal(_))).then_some(id)
            })
            .expect("sibling expression outside call scope");
        let binding = body
            .body
            .bindings
            .iter()
            .next()
            .map(|(id, _)| id)
            .expect("parameter binding");
        let root_scope = body.scopes.root;

        let mut ctx = InferenceContext::new(db, func, body, imports);
        let owner = TypeId::new(
            db,
            DeclOrigin::Source(file_id),
            FqName::new(
                SmolStr::new_static(""),
                vec![SmolStr::new_static("C")].into_boxed_slice(),
            ),
        );
        let int_ty = crate::infer_compat::kotlin_view::builtin(db, ctx.view, "Int");
        let err_ty = Type::new_error(db);
        let dummy_resolved = ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 0,
        };
        let make_diag = || {
            Diagnostic::new(
                DiagnosticKind::KTypeMismatch,
                TextRange::new(TextSize::new(0), TextSize::new(1)),
            )
        };
        let make_unstable = |ty| UnstableSmartcast {
            declared: ty,
            report: make_diag(),
        };
        let make_pending = |expr, ty| PendingLocalSmartcast {
            read_expr: expr,
            owner: func,
            binding,
            read: LocalRead {
                body: func,
                expr,
                scope: root_scope,
                at: TextSize::new(0),
                narrowed: Some(ty),
            },
            kind: DiagnosticKind::KCapturedVariableSmartcastImpossible,
            declared: ty,
            narrowed: ty,
            recorded_smart_cast: true,
            suppress_diagnostic: false,
        };
        let make_test = |ty| UnstableTypeTest {
            narrowed: ty,
            demands: smallvec::smallvec![SmartcastDemand::Member(make_unstable(ty))],
        };
        let make_invocation = |idx| Invocation {
            polymorphic_signature: false,
            member: (owner, idx),
            vararg_element: None,
            method_type_params: None,
            signature_parameters: None,
            signature_result: None,
            unchecked_args: Vec::new(),
            unchecked_bound: false,
        };
        let make_kt_invocation = |idx| KotlinInvocationFact {
            member: (owner, idx),
            is_constructor: false,
            vararg_element: None,
            signature_parameters: None,
            signature_result: None,
            extension_receiver: None,
            suspend: false,
            awaits_completion: false,
        };
        let make_contract = || CallContractNarrowings {
            on_true: vec![(NarrowTarget::Local(binding), Narrowing::NotNull)],
            on_false: Vec::new(),
            on_null: Vec::new(),
            on_not_null: Vec::new(),
        };
        let make_nested = |expr| crate::infer_compat::walk::NestedCall {
            call: expr,
            owner,
            declared_bounds: Vec::new(),
            pairs: vec![(int_ty, int_ty)],
            joined: Vec::new(),
            ret: int_ty,
            throws: Vec::new(),
            exact: Vec::new(),
            recorded: Vec::new(),
            pending: Vec::new(),
        };
        let make_schema = || SchemaSources {
            schema: owner,
            columns: Box::new([]),
        };
        let freeze_point = ctx.refinements.freeze_point();

        // Pre-populate every live field on `arg_expr` (inside call scope) and
        // `sibling_expr` (outside call scope) so restore must preserve both.
        for &pre in &[arg_expr, sibling_expr] {
            ctx.in_progress.record_expr(pre, InferTy::Resolved(int_ty));
            ctx.in_progress.contextual_integer_types.insert(pre, int_ty);
            ctx.in_progress.dispatch_receivers.insert(pre, int_ty);
            ctx.in_progress.dispatch_receiver_types.insert(pre, int_ty);
            ctx.in_progress.schema_sources.insert(pre, make_schema());
            ctx.in_progress
                .call_resolutions
                .insert(pre, Some((owner, 1)));
            ctx.in_progress
                .call_candidates
                .insert(pre, vec![dummy_resolved.clone()]);
            ctx.in_progress
                .refused_call_candidates
                .insert(pre, vec![dummy_resolved.clone()]);
            ctx.in_progress.reported_calls.insert(pre);
            ctx.in_progress
                .path_resolutions
                .insert(pre, dummy_resolved.clone());
            ctx.in_progress
                .field_resolutions
                .insert(pre, Some((owner, 2)));
            ctx.in_progress
                .method_ref_resolutions
                .insert(pre, Some((owner, 3)));
            ctx.in_progress
                .constructor_resolutions
                .insert(pre, (owner, 4));
            ctx.in_progress
                .delegated_constructors
                .insert(pre, (owner, 5));
            ctx.in_progress.invocations.insert(pre, make_invocation(6));
            ctx.in_progress.assignment_targets.insert(pre, int_ty);
            ctx.in_progress.raw_method_ref_qualifiers.insert(pre, true);
            ctx.in_progress
                .method_type_args
                .insert(pre, (owner, vec![int_ty]));
            ctx.in_progress
                .type_names
                .insert(pre, TypeName::Type(owner));
            ctx.in_progress.self_recursive_calls.insert(pre);
            ctx.in_progress
                .unstable_smartcasts
                .insert(pre, make_unstable(int_ty));
            ctx.in_progress
                .unstable_type_tests
                .insert(pre, make_test(int_ty));
            ctx.in_progress
                .pending_local_smartcasts
                .insert(pre, make_pending(pre, int_ty));
            ctx.operator_resolutions.insert(pre, (owner, 7));
            ctx.invoked_operators.insert(pre, (owner, 8));
            ctx.value_callees.insert(pre, (func, binding));
            ctx.smart_casts.insert(pre);
            ctx.smart_cast_reads.insert(pre);
            ctx.smart_cast_declared_types.insert(pre, (int_ty, int_ty));
            ctx.call_arg_targets.insert(pre, vec![(arg_expr, int_ty)]);
            ctx.call_contract_narrowings.insert(pre, make_contract());
            ctx.captured_results.insert(pre, int_ty);
            ctx.targeted_calls.insert(pre);
            ctx.lambda_targets.insert(pre, int_ty);
            ctx.java_property_calls.insert(pre);
            ctx.open_calls.insert(pre);
            ctx.in_place_closures.insert(pre);
            ctx.unclassified_closures.insert(pre);
            ctx.in_place_lambdas
                .insert(pre, InvocationKind::ExactlyOnce);
            ctx.inline_loop_lambdas.insert(pre);
            ctx.postponed_consumed_args.insert(pre);
            ctx.nested_calls.insert(pre, make_nested(arg_expr));
            ctx.kotlin_nested_no_information
                .insert(pre, vec![(0, SmolStr::new_static("T"))]);
            ctx.kotlin_callable_refs.insert(
                pre,
                CallableRefMeta {
                    property_mutable: Some(false),
                    adapted: true,
                    accepts_nullable_receiver: true,
                },
            );
            ctx.kotlin_suspended.insert(pre, freeze_point);
            ctx.kotlin_joined_lambda_results
                .insert(pre, vec![Some(arg_expr)]);
            ctx.kotlin_invocations.insert(pre, make_kt_invocation(9));
            ctx.intrinsic_signatures.insert(pre, int_ty);
            ctx.sam_conversions.insert(pre, (int_ty, int_ty));
            ctx.kotlin_reference_sites
                .insert(pre, (Some(int_ty), false, SmolStr::new_static("f")));
            ctx.postponed_branch_results.insert(pre);
            ctx.inferred_invocations.insert(pre);
        }

        let saved = SavedCallState::snapshot(&mut ctx, call_expr);
        clear_call_state(&mut ctx, call_expr);

        // Speculatively remove every preexisting `arg_expr` entry and write
        // speculative entries on `call_expr` across all 53 live fields.
        ctx.in_progress.expr_tys.remove(arg_expr);
        ctx.in_progress.contextual_integer_types.remove(&arg_expr);
        ctx.in_progress.dispatch_receivers.remove(&arg_expr);
        ctx.in_progress.dispatch_receiver_types.remove(&arg_expr);
        ctx.in_progress.schema_sources.remove(&arg_expr);
        ctx.in_progress.call_resolutions.remove(arg_expr);
        ctx.in_progress.call_candidates.remove(&arg_expr);
        ctx.in_progress.refused_call_candidates.remove(&arg_expr);
        ctx.in_progress.reported_calls.remove(&arg_expr);
        ctx.in_progress.path_resolutions.remove(arg_expr);
        ctx.in_progress.field_resolutions.remove(arg_expr);
        ctx.in_progress.method_ref_resolutions.remove(arg_expr);
        ctx.in_progress.constructor_resolutions.remove(&arg_expr);
        ctx.in_progress.delegated_constructors.remove(&arg_expr);
        ctx.in_progress.invocations.remove(&arg_expr);
        ctx.in_progress.assignment_targets.remove(&arg_expr);
        ctx.in_progress.raw_method_ref_qualifiers.remove(&arg_expr);
        ctx.in_progress.method_type_args.remove(&arg_expr);
        ctx.in_progress.type_names.remove(&arg_expr);
        ctx.in_progress.self_recursive_calls.remove(&arg_expr);
        ctx.in_progress.unstable_smartcasts.remove(&arg_expr);
        ctx.in_progress.unstable_type_tests.remove(&arg_expr);
        ctx.in_progress.pending_local_smartcasts.remove(&arg_expr);
        ctx.operator_resolutions.remove(&arg_expr);
        ctx.invoked_operators.remove(&arg_expr);
        ctx.value_callees.remove(&arg_expr);
        ctx.smart_casts.remove(&arg_expr);
        ctx.smart_cast_reads.remove(&arg_expr);
        ctx.smart_cast_declared_types.remove(&arg_expr);
        ctx.call_arg_targets.remove(&arg_expr);
        ctx.call_contract_narrowings.remove(&arg_expr);
        ctx.captured_results.remove(&arg_expr);
        ctx.targeted_calls.remove(&arg_expr);
        ctx.lambda_targets.remove(&arg_expr);
        ctx.java_property_calls.remove(&arg_expr);
        ctx.open_calls.remove(&arg_expr);
        ctx.in_place_closures.remove(&arg_expr);
        ctx.unclassified_closures.remove(&arg_expr);
        ctx.in_place_lambdas.remove(&arg_expr);
        ctx.inline_loop_lambdas.remove(&arg_expr);
        ctx.postponed_consumed_args.remove(&arg_expr);
        ctx.nested_calls.remove(&arg_expr);
        ctx.kotlin_nested_no_information.remove(&arg_expr);
        ctx.kotlin_callable_refs.remove(&arg_expr);
        ctx.kotlin_suspended.remove(&arg_expr);
        ctx.kotlin_joined_lambda_results.remove(&arg_expr);
        ctx.kotlin_invocations.remove(&arg_expr);
        ctx.intrinsic_signatures.remove(&arg_expr);
        ctx.sam_conversions.remove(&arg_expr);
        ctx.kotlin_reference_sites.remove(&arg_expr);
        ctx.postponed_branch_results.remove(&arg_expr);
        ctx.inferred_invocations.remove(&arg_expr);

        ctx.in_progress
            .record_expr(call_expr, InferTy::Resolved(err_ty));
        ctx.in_progress
            .contextual_integer_types
            .insert(call_expr, err_ty);
        ctx.in_progress.dispatch_receivers.insert(call_expr, err_ty);
        ctx.in_progress
            .dispatch_receiver_types
            .insert(call_expr, err_ty);
        ctx.in_progress
            .schema_sources
            .insert(call_expr, make_schema());
        ctx.in_progress
            .call_resolutions
            .insert(call_expr, Some((owner, 10)));
        ctx.in_progress
            .call_candidates
            .insert(call_expr, vec![dummy_resolved.clone()]);
        ctx.in_progress
            .refused_call_candidates
            .insert(call_expr, vec![dummy_resolved.clone()]);
        ctx.in_progress.reported_calls.insert(call_expr);
        ctx.in_progress
            .path_resolutions
            .insert(call_expr, dummy_resolved.clone());
        ctx.in_progress
            .field_resolutions
            .insert(call_expr, Some((owner, 11)));
        ctx.in_progress
            .method_ref_resolutions
            .insert(call_expr, Some((owner, 12)));
        ctx.in_progress
            .constructor_resolutions
            .insert(call_expr, (owner, 13));
        ctx.in_progress
            .delegated_constructors
            .insert(call_expr, (owner, 14));
        ctx.in_progress
            .invocations
            .insert(call_expr, make_invocation(15));
        ctx.in_progress.assignment_targets.insert(call_expr, err_ty);
        ctx.in_progress
            .raw_method_ref_qualifiers
            .insert(call_expr, false);
        ctx.in_progress
            .method_type_args
            .insert(call_expr, (owner, vec![err_ty]));
        ctx.in_progress
            .type_names
            .insert(call_expr, TypeName::ClassLiteral(owner));
        ctx.in_progress.self_recursive_calls.insert(call_expr);
        ctx.in_progress
            .unstable_smartcasts
            .insert(call_expr, make_unstable(err_ty));
        ctx.in_progress
            .unstable_type_tests
            .insert(call_expr, make_test(err_ty));
        ctx.in_progress
            .pending_local_smartcasts
            .insert(call_expr, make_pending(call_expr, err_ty));
        ctx.operator_resolutions.insert(call_expr, (owner, 16));
        ctx.invoked_operators.insert(call_expr, (owner, 17));
        ctx.value_callees.insert(call_expr, (func, binding));
        ctx.smart_casts.insert(call_expr);
        ctx.smart_cast_reads.insert(call_expr);
        ctx.smart_cast_declared_types
            .insert(call_expr, (err_ty, err_ty));
        ctx.call_arg_targets
            .insert(call_expr, vec![(call_expr, err_ty)]);
        ctx.call_contract_narrowings
            .insert(call_expr, make_contract());
        ctx.captured_results.insert(call_expr, err_ty);
        ctx.targeted_calls.insert(call_expr);
        ctx.lambda_targets.insert(call_expr, err_ty);
        ctx.java_property_calls.insert(call_expr);
        ctx.open_calls.insert(call_expr);
        ctx.in_place_closures.insert(call_expr);
        ctx.unclassified_closures.insert(call_expr);
        ctx.in_place_lambdas
            .insert(call_expr, InvocationKind::AtLeastOnce);
        ctx.inline_loop_lambdas.insert(call_expr);
        ctx.postponed_consumed_args.insert(call_expr);
        ctx.nested_calls.insert(call_expr, make_nested(call_expr));
        ctx.kotlin_nested_no_information
            .insert(call_expr, vec![(1, SmolStr::new_static("U"))]);
        ctx.kotlin_callable_refs.insert(
            call_expr,
            CallableRefMeta {
                property_mutable: None,
                adapted: false,
                accepts_nullable_receiver: false,
            },
        );
        ctx.kotlin_suspended.insert(call_expr, freeze_point);
        ctx.kotlin_joined_lambda_results
            .insert(call_expr, vec![None]);
        ctx.kotlin_invocations
            .insert(call_expr, make_kt_invocation(18));
        ctx.intrinsic_signatures.insert(call_expr, err_ty);
        ctx.sam_conversions.insert(call_expr, (err_ty, err_ty));
        ctx.kotlin_reference_sites
            .insert(call_expr, (None, true, SmolStr::new_static("g")));
        ctx.postponed_branch_results.insert(call_expr);
        ctx.inferred_invocations.insert(call_expr);
        ctx.deferred_lambdas.push(DeferredLambda {
            expr_id: call_expr,
            visit_count: 1,
            entry: freeze_point,
        });
        ctx.refinements
            .narrow_target(&NarrowTarget::Local(binding), Narrowing::NotNull);

        saved.restore(&mut ctx);

        // 1. Every speculative entry on `call_expr` must be gone.
        assert!(ctx.in_progress.expr_tys.get(call_expr).is_none());
        assert!(
            !ctx.in_progress
                .contextual_integer_types
                .contains_key(&call_expr)
        );
        assert!(!ctx.in_progress.dispatch_receivers.contains_key(&call_expr));
        assert!(
            !ctx.in_progress
                .dispatch_receiver_types
                .contains_key(&call_expr)
        );
        assert!(!ctx.in_progress.schema_sources.contains_key(&call_expr));
        assert!(ctx.in_progress.call_resolutions.get(call_expr).is_none());
        assert!(!ctx.in_progress.call_candidates.contains_key(&call_expr));
        assert!(
            !ctx.in_progress
                .refused_call_candidates
                .contains_key(&call_expr)
        );
        assert!(!ctx.in_progress.reported_calls.contains(&call_expr));
        assert!(ctx.in_progress.path_resolutions.get(call_expr).is_none());
        assert!(ctx.in_progress.field_resolutions.get(call_expr).is_none());
        assert!(
            ctx.in_progress
                .method_ref_resolutions
                .get(call_expr)
                .is_none()
        );
        assert!(
            !ctx.in_progress
                .constructor_resolutions
                .contains_key(&call_expr)
        );
        assert!(
            !ctx.in_progress
                .delegated_constructors
                .contains_key(&call_expr)
        );
        assert!(!ctx.in_progress.invocations.contains_key(&call_expr));
        assert!(!ctx.in_progress.assignment_targets.contains_key(&call_expr));
        assert!(
            !ctx.in_progress
                .raw_method_ref_qualifiers
                .contains_key(&call_expr)
        );
        assert!(!ctx.in_progress.method_type_args.contains_key(&call_expr));
        assert!(!ctx.in_progress.type_names.contains_key(&call_expr));
        assert!(!ctx.in_progress.self_recursive_calls.contains(&call_expr));
        assert!(!ctx.in_progress.unstable_smartcasts.contains_key(&call_expr));
        assert!(!ctx.in_progress.unstable_type_tests.contains_key(&call_expr));
        assert!(
            !ctx.in_progress
                .pending_local_smartcasts
                .contains_key(&call_expr)
        );
        assert!(!ctx.operator_resolutions.contains_key(&call_expr));
        assert!(!ctx.invoked_operators.contains_key(&call_expr));
        assert!(!ctx.value_callees.contains_key(&call_expr));
        assert!(!ctx.smart_casts.contains(&call_expr));
        assert!(!ctx.smart_cast_reads.contains(&call_expr));
        assert!(!ctx.smart_cast_declared_types.contains_key(&call_expr));
        assert!(!ctx.call_arg_targets.contains_key(&call_expr));
        assert!(!ctx.call_contract_narrowings.contains_key(&call_expr));
        assert!(!ctx.captured_results.contains_key(&call_expr));
        assert!(!ctx.targeted_calls.contains(&call_expr));
        assert!(!ctx.lambda_targets.contains_key(&call_expr));
        assert!(!ctx.java_property_calls.contains(&call_expr));
        assert!(!ctx.open_calls.contains(&call_expr));
        assert!(!ctx.in_place_closures.contains(&call_expr));
        assert!(!ctx.unclassified_closures.contains(&call_expr));
        assert!(!ctx.in_place_lambdas.contains_key(&call_expr));
        assert!(!ctx.inline_loop_lambdas.contains(&call_expr));
        assert!(!ctx.postponed_consumed_args.contains(&call_expr));
        assert!(!ctx.nested_calls.contains_key(&call_expr));
        assert!(!ctx.kotlin_nested_no_information.contains_key(&call_expr));
        assert!(!ctx.kotlin_callable_refs.contains_key(&call_expr));
        assert!(!ctx.kotlin_suspended.contains_key(&call_expr));
        assert!(!ctx.kotlin_joined_lambda_results.contains_key(&call_expr));
        assert!(!ctx.kotlin_invocations.contains_key(&call_expr));
        assert!(!ctx.intrinsic_signatures.contains_key(&call_expr));
        assert!(!ctx.sam_conversions.contains_key(&call_expr));
        assert!(!ctx.kotlin_reference_sites.contains_key(&call_expr));
        assert!(!ctx.postponed_branch_results.contains(&call_expr));
        assert!(!ctx.inferred_invocations.contains(&call_expr));
        assert!(ctx.deferred_lambdas.is_empty());
        assert!(!ctx.refinements.has_narrowing(&NarrowTarget::Local(binding)));

        // 2. Every preexisting entry on both `arg_expr` (in-scope) and
        //    `sibling_expr` (out-of-scope) must be intact.
        for &pre in &[arg_expr, sibling_expr] {
            assert_eq!(
                ctx.in_progress.expr_tys.get(pre),
                Some(&InferTy::Resolved(int_ty))
            );
            assert_eq!(
                ctx.in_progress.contextual_integer_types.get(&pre),
                Some(&int_ty)
            );
            assert_eq!(ctx.in_progress.dispatch_receivers.get(&pre), Some(&int_ty));
            assert_eq!(
                ctx.in_progress.dispatch_receiver_types.get(&pre),
                Some(&int_ty)
            );
            assert!(ctx.in_progress.schema_sources.contains_key(&pre));
            assert_eq!(
                ctx.in_progress.call_resolutions.get(pre),
                Some(&Some((owner, 1)))
            );
            assert!(ctx.in_progress.call_candidates.contains_key(&pre));
            assert!(ctx.in_progress.refused_call_candidates.contains_key(&pre));
            assert!(ctx.in_progress.reported_calls.contains(&pre));
            assert_eq!(
                ctx.in_progress.path_resolutions.get(pre),
                Some(&dummy_resolved)
            );
            assert_eq!(
                ctx.in_progress.field_resolutions.get(pre),
                Some(&Some((owner, 2)))
            );
            assert_eq!(
                ctx.in_progress.method_ref_resolutions.get(pre),
                Some(&Some((owner, 3)))
            );
            assert_eq!(
                ctx.in_progress.constructor_resolutions.get(&pre),
                Some(&(owner, 4))
            );
            assert_eq!(
                ctx.in_progress.delegated_constructors.get(&pre),
                Some(&(owner, 5))
            );
            assert_eq!(
                ctx.in_progress.invocations.get(&pre).map(|i| i.member),
                Some((owner, 6))
            );
            assert_eq!(ctx.in_progress.assignment_targets.get(&pre), Some(&int_ty));
            assert_eq!(
                ctx.in_progress.raw_method_ref_qualifiers.get(&pre),
                Some(&true)
            );
            assert_eq!(
                ctx.in_progress.method_type_args.get(&pre),
                Some(&(owner, vec![int_ty]))
            );
            assert!(ctx.in_progress.type_names.contains_key(&pre));
            assert!(ctx.in_progress.self_recursive_calls.contains(&pre));
            assert_eq!(
                ctx.in_progress
                    .unstable_smartcasts
                    .get(&pre)
                    .map(|u| u.declared),
                Some(int_ty)
            );
            assert_eq!(
                ctx.in_progress
                    .unstable_type_tests
                    .get(&pre)
                    .map(|t| t.narrowed),
                Some(int_ty)
            );
            assert_eq!(
                ctx.in_progress
                    .pending_local_smartcasts
                    .get(&pre)
                    .map(|p| p.declared),
                Some(int_ty)
            );
            assert_eq!(ctx.operator_resolutions.get(&pre), Some(&(owner, 7)));
            assert_eq!(ctx.invoked_operators.get(&pre), Some(&(owner, 8)));
            assert_eq!(ctx.value_callees.get(&pre), Some(&(func, binding)));
            assert!(ctx.smart_casts.contains(&pre));
            assert!(ctx.smart_cast_reads.contains(&pre));
            assert_eq!(
                ctx.smart_cast_declared_types.get(&pre),
                Some(&(int_ty, int_ty))
            );
            assert_eq!(
                ctx.call_arg_targets.get(&pre),
                Some(&vec![(arg_expr, int_ty)])
            );
            assert_eq!(
                ctx.call_contract_narrowings
                    .get(&pre)
                    .map(|c| c.on_true.len()),
                Some(1)
            );
            assert_eq!(ctx.captured_results.get(&pre), Some(&int_ty));
            assert!(ctx.targeted_calls.contains(&pre));
            assert_eq!(ctx.lambda_targets.get(&pre), Some(&int_ty));
            assert!(ctx.java_property_calls.contains(&pre));
            assert!(ctx.open_calls.contains(&pre));
            assert!(ctx.in_place_closures.contains(&pre));
            assert!(ctx.unclassified_closures.contains(&pre));
            assert_eq!(
                ctx.in_place_lambdas.get(&pre),
                Some(&InvocationKind::ExactlyOnce)
            );
            assert!(ctx.inline_loop_lambdas.contains(&pre));
            assert!(ctx.postponed_consumed_args.contains(&pre));
            assert!(ctx.nested_calls.contains_key(&pre));
            assert_eq!(
                ctx.kotlin_nested_no_information.get(&pre),
                Some(&vec![(0, SmolStr::new_static("T"))])
            );
            assert!(
                ctx.kotlin_callable_refs
                    .get(&pre)
                    .is_some_and(|m| m.adapted)
            );
            assert_eq!(ctx.kotlin_suspended.get(&pre), Some(&freeze_point));
            assert_eq!(
                ctx.kotlin_joined_lambda_results.get(&pre),
                Some(&vec![Some(arg_expr)])
            );
            assert_eq!(
                ctx.kotlin_invocations.get(&pre).map(|k| k.member),
                Some((owner, 9))
            );
            assert_eq!(ctx.intrinsic_signatures.get(&pre), Some(&int_ty));
            assert_eq!(ctx.sam_conversions.get(&pre), Some(&(int_ty, int_ty)));
            assert_eq!(
                ctx.kotlin_reference_sites.get(&pre),
                Some(&(Some(int_ty), false, SmolStr::new_static("f")))
            );
            assert!(ctx.postponed_branch_results.contains(&pre));
            assert!(ctx.inferred_invocations.contains(&pre));
        }
    }
