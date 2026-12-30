// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which parameters the argument being typed in a Kotlin call may name,
//! read by completion through the same argument mapping and applicability
//! that resolve the call.

use rowan::TextRange;
use vlie_def::{KotlinValueParam, LastArgument};
use vlie_hir::{Expr, ExprId, FunctionLoc, InferenceResult};
use vlie_resolve::ResolvedName;
use vlie_salsa::{Db, DeclOrigin, TypeId};
use vlie_types::{InferTy, Type};

use crate::context::InferenceContext;

use super::candidate::{Candidate, Site};
use super::kotlin_call::KotlinSelection;
use super::overload::arg_type;

/// [`crate::kotlin_nameable_parameters`], reading the argument types from
/// `inference`, the body's own result.
pub(crate) fn nameable_parameters<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    inference: &InferenceResult<'db>,
    expr: ExprId<'db>,
    candidates: &[(TypeId<'db>, u32)],
    typed: TextRange,
) -> Option<Vec<Vec<usize>>> {
    let file = db.lookup_file(func.file(db))?;
    let body = vlie_hir::function_body(db, func);
    let Expr::Call {
        args, arg_names, ..
    } = &body.body.exprs[expr]
    else {
        return None;
    };
    let ctx = InferenceContext::new(
        db,
        func,
        body.clone(),
        vlie_resolve::file_import_map(db, file),
    );
    let mut written = Vec::new();
    let mut names = Vec::new();
    let mut position = 0;
    let body_base = vlie_hir::body_base_offset(db, func);
    for (index, &arg) in args.iter().enumerate() {
        let range = body.source_map.expr_range_at(arg, body_base);
        if typed.contains_range(range) {
            continue;
        }
        if range.end() <= typed.start() {
            position = written.len() + 1;
        }
        written.push(arg);
        names.push(arg_names.get(index).cloned().flatten());
    }
    let arg_tys: Vec<InferTy<'db>> = written
        .iter()
        .map(|&arg| {
            let ty = inference.expr_types.get(arg);
            InferTy::Resolved(ty.unwrap_or_else(|| Type::new_error(db)))
        })
        .collect();
    let last_argument = super::call::last_argument_of(&ctx, expr);
    Some(
        candidates
            .iter()
            .map(|&(owner, member_index)| {
                // A facade's member is a top-level function of its file.
                let name = match owner.origin(db) {
                    DeclOrigin::Source(file) if ctx.type_decl(owner).is_kotlin_file_facade(db) => {
                        ResolvedName::TopLevelFn {
                            file,
                            item_index: member_index,
                        }
                    }
                    _ => ResolvedName::Member {
                        owner,
                        member_index,
                    },
                };
                let Some(params) = super::kotlin_call::kt_candidate_params(&ctx, &name)
                    .or_else(|| super::kotlin_call::classpath_parameters(&ctx, &name))
                else {
                    return Vec::new();
                };
                open_parameters(
                    &ctx,
                    &name,
                    &params,
                    &written,
                    &names,
                    &arg_tys,
                    position,
                    last_argument,
                )
            })
            .collect(),
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "the candidate and the call's written arguments, read once each"
)]
fn open_parameters<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
    params: &[KotlinValueParam],
    written: &[ExprId<'db>],
    names: &[Option<smol_str::SmolStr>],
    arg_tys: &[InferTy<'db>],
    position: usize,
    last_argument: LastArgument,
) -> Vec<usize> {
    // The call may still be missing arguments, so none is required yet.
    let lenient: Vec<KotlinValueParam> = params
        .iter()
        .map(|p| KotlinValueParam {
            has_default: true,
            ..p.clone()
        })
        .collect();
    let candidate = Candidate::of(ctx, name, Site::Declared);
    (0..params.len())
        .filter(|&index| {
            let mut all = names.to_vec();
            all.insert(position, Some(params[index].name.clone()));
            let Some(mut mapping) =
                vlie_def::map_kotlin_call_args(&lenient, all.len(), &all, last_argument)
            else {
                return false;
            };
            mapping.remove(position);
            candidate
                .as_ref()
                .filter(|c| c.params.len() == params.len())
                .is_none_or(|c| fits(ctx, c.clone(), params, &mapping, written, arg_tys))
        })
        .collect()
}

/// Whether the `written` arguments fit the parameters `mapping` puts them to.
fn fits<'db>(
    ctx: &InferenceContext<'db>,
    mut candidate: Candidate<'db>,
    params: &[KotlinValueParam],
    mapping: &[Option<usize>],
    written: &[ExprId<'db>],
    arg_tys: &[InferTy<'db>],
) -> bool {
    let vararg = params.iter().position(|p| p.is_vararg);
    let anything = Type::new_error(ctx.db);
    candidate.params = mapping
        .iter()
        .zip(written)
        .map(|(param, &arg)| {
            let formal = match param {
                Some(index) => candidate.params.get(*index),
                // A spread gives the vararg an array, not an element.
                None if matches!(ctx.bwsm.body.exprs[arg], Expr::Spread(_)) => None,
                None => vararg.and_then(|index| candidate.params.get(index)),
            };
            // A type variable takes whatever inference solves it to.
            formal
                .copied()
                .filter(|ty| !ty.has_type_param(ctx.db))
                .unwrap_or(anything)
        })
        .collect();
    candidate.varargs = false;
    candidate.type_params = None;
    let types: Vec<_> = arg_tys.iter().map(|ty| arg_type(ctx, ty)).collect();
    KotlinSelection::among(ctx, vec![candidate], &types, written)
        .applicable_candidate()
        .is_some()
}
