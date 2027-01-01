// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `extension` in `vlie-infer-flow`.

use vlie_hir::{ExprId, FunctionLoc, MemberId};
use vlie_infer_kt_lookup::candidate::CandidateOps as _;
use vlie_resolve::ResolvedName;
use vlie_salsa::{Db, DeclOrigin};
use vlie_types::{InferTy, Type};

use vlie_infer_ctx::context::InferenceContext;
use vlie_infer_ctx::state::{Candidate, Site};
use vlie_infer_kt_conventions::kotlin_call_selection::KotlinSelection;
use vlie_infer_kt_lookup::receivers::Reached;

use vlie_infer_kt_call::extension::candidate;
use vlie_infer_kt_dispatch::extension::extensions_accepting;
use vlie_infer_resolve::extension::ExtensionKind;
use vlie_infer_resolve::extension::top_level_property_type;

/// Callable applicable.
pub fn callable_applicable<'db, Walk: vlie_infer_ctx::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    arguments: &vlie_infer_ctx::state::CallArguments<'_, 'db, InferTy<'db>>,
    explicit_type_args: &[Type<'db>],
    receiver: Option<Type<'db>>,
    member: MemberId<'db>,
    kind: ExtensionKind,
) -> bool {
    let vlie_infer_ctx::state::CallArguments {
        exprs: args,
        types: arg_tys,
    } = *arguments;
    match kind {
        ExtensionKind::Function => {
            let fn_name = match member.owner.origin(ctx.db) {
                DeclOrigin::Source(file)
                    if ctx.type_decl(member.owner).is_kotlin_file_facade(ctx.db) =>
                {
                    ResolvedName::TopLevelFn {
                        file,
                        item_index: member.index,
                    }
                }
                _ => ResolvedName::Member {
                    owner: member.owner,
                    member_index: member.index,
                },
            };
            let cand = if let Some(recv_ty) = receiver {
                let Some(ext) = Candidate::extension_function(ctx, &fn_name, Site::Declared) else {
                    return false;
                };
                if vlie_infer_kt_lookup::delegate::receiver_solution(ctx, &ext, recv_ty).is_none() {
                    return false;
                }
                let Some(mut cand) = candidate(ctx, call, &Reached::declared(fn_name)) else {
                    return false;
                };
                cand.called_on = Some(recv_ty);
                cand
            } else {
                let Some(cand) = Candidate::of(ctx, &fn_name, Site::Declared) else {
                    return false;
                };
                cand
            };
            let selection = KotlinSelection::of_candidates::<Walk>(
                ctx,
                vec![cand],
                call,
                arg_tys,
                args,
                explicit_type_args,
            );
            selection.applicable_candidate().is_some()
        }
        ExtensionKind::Property => {
            let prop_ty = if let Some(recv_ty) = receiver {
                let name = ResolvedName::Member {
                    owner: member.owner,
                    member_index: member.index,
                };
                let Some(ext) = Candidate::extension_property(ctx, &name, None) else {
                    return false;
                };
                let Some(probed) =
                    vlie_infer_kt_call::delegate::extension_probe(ctx, &ext, recv_ty)
                else {
                    return false;
                };
                probed.probe()
            } else {
                let Some(ty) = top_level_property_type(ctx, member) else {
                    return false;
                };
                ty
            };
            !vlie_infer_kt_call::call::value_not_invokable(ctx, call, &InferTy::Resolved(prop_ty))
        }
    }
}

/// Which top-level `candidates` can resolve the call expression `call` in
/// `func`, one answer for each in their order.
///
/// When `receiver` is `Some`, each candidate is checked as an extension on
/// that receiver (receiver compatibility plus call-argument applicability for
/// functions, or invokability for properties). When `receiver` is `None`, each
/// candidate is checked as a non-extension top-level function (argument
/// applicability) or top-level property (invokability).
pub fn callables_applicable_to_call<'db, Walk: vlie_infer_ctx::ExprWalk<'db>>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    call: ExprId<'db>,
    receiver: Option<Type<'db>>,
    candidates: &[(MemberId<'db>, ExtensionKind)],
) -> Vec<bool> {
    let Some(file) = db.lookup_file(func.file(db)) else {
        return vec![false; candidates.len()];
    };
    let body = vlie_hir::function_body(db, func);
    if (call.into_raw().into_u32() as usize) >= body.body.exprs.len() {
        return vec![false; candidates.len()];
    }
    let call = match &body.body.exprs[call] {
        vlie_hir::Expr::SafeCall { call, .. } => *call,
        _ => call,
    };
    if (call.into_raw().into_u32() as usize) >= body.body.exprs.len() {
        return vec![false; candidates.len()];
    }
    let vlie_hir::Expr::Call {
        args, type_args, ..
    } = &body.body.exprs[call]
    else {
        return match receiver {
            Some(ty) => extensions_accepting(db, func, ty, candidates),
            None => vec![true; candidates.len()],
        };
    };
    let inferred = vlie_ty_base::provider::inference_cyclic(db, func);
    let arg_tys: Vec<InferTy<'db>> = args
        .iter()
        .map(|&arg| {
            InferTy::Resolved(
                inferred
                    .expr_types
                    .get(arg)
                    .unwrap_or_else(|| Type::new_error(db)),
            )
        })
        .collect();
    let ctx = InferenceContext::new(
        db,
        func,
        body.clone(),
        vlie_resolve::file_import_map(db, file),
    );
    let explicit_type_args = vlie_infer_java_call::overload::explicit_type_arg_types(
        &ctx,
        type_args,
        ctx.expr_position(call),
    );
    candidates
        .iter()
        .map(|&(member, kind)| {
            callable_applicable::<Walk>(
                &ctx,
                call,
                &vlie_infer_ctx::state::CallArguments {
                    exprs: args,
                    types: &arg_tys,
                },
                &explicit_type_args,
                receiver,
                member,
                kind,
            )
        })
        .collect()
}
