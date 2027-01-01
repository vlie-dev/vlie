// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which parameters the argument being typed in a Kotlin call may name,
//! read by completion through the same argument mapping and applicability
//! that resolve the call.

use rowan::TextRange;
use vlie_binary_declarations::KotlinValueParam;
use vlie_hir_queries::{Expr, ExprId, FunctionLoc, InferenceResult, MemberId};
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_item_tree::LastArgument;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{Db, DeclOrigin, TypeId};
use vlie_type_model::{InferTy, Type};

use vlie_inference_context::context::InferenceContext;

use vlie_inference_call_completion_kotlin::kotlin_call_selection::KotlinSelection;
use vlie_inference_candidate_mapping_kotlin::kotlin_call_mapping::effective_kotlin_parameters;
use vlie_inference_context::state::{Candidate, Site};
use vlie_inference_receiver_lookup::overload_inputs::arg_type;

/// `crate::kotlin_nameable_parameters`, reading the argument types from
/// `inference`, the body's own result.
pub fn nameable_parameters<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    inference: &InferenceResult<'db>,
    expr: ExprId<'db>,
    candidates: &[(TypeId<'db>, u32)],
    typed: TextRange,
) -> Option<Vec<Vec<usize>>> {
    let file = db.lookup_file(func.file(db))?;
    let body = vlie_hir_queries::function_body(db, func);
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
        vlie_name_resolution::file_import_map(db, file),
    );
    let mut written = Vec::new();
    let mut names = Vec::new();
    let mut position = 0;
    let body_base = vlie_hir_queries::body_base_offset(db, func);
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
    let types: Vec<Type<'db>> = written
        .iter()
        .map(|&arg| {
            let ty = inference.expr_types.get(arg);
            arg_type(
                &ctx,
                &InferTy::Resolved(ty.unwrap_or_else(|| Type::new_error(db))),
            )
        })
        .collect();
    let last_argument = vlie_inference_receiver_lookup::call_site::last_argument_of(&ctx, expr);
    Some(
        candidates
            .iter()
            .map(|&(owner, member_index)| {
                db.unwind_if_revision_cancelled();
                let name = declared_name(&ctx, owner, member_index);
                let Some((params, vararg_is_element)) = effective_kotlin_parameters(&ctx, &name)
                else {
                    return Vec::new();
                };
                if params.iter().all(|p| p.name.is_empty()) {
                    return Vec::new();
                }
                open_parameters::<Walk>(
                    &ctx,
                    &name,
                    &params,
                    vararg_is_element,
                    &written,
                    &names,
                    &types,
                    position,
                    last_argument,
                )
            })
            .collect(),
    )
}

/// The method or constructor `member_index` of `owner` as a call resolves to it.
fn declared_name<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> ResolvedName<'db> {
    match owner.origin(ctx.db) {
        // A facade's member is a top-level function of its file.
        DeclOrigin::Source(file) if ctx.type_decl(owner).is_kotlin_file_facade(ctx.db) => {
            ResolvedName::TopLevelFn {
                file,
                item_index: member_index,
            }
        }
        _ => ResolvedName::Member {
            owner,
            member_index,
        },
    }
}

/// The value parameters to which a Kotlin call in the body of `func` passes
/// the arguments of each of `members`: with the names an argument can give
/// them, empty where it can give none, and the defaults, those inherited from
/// an overridden function too. `None` for a Java method that inherits neither.
pub fn kotlin_value_parameters<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    members: &[MemberId<'db>],
) -> Vec<Option<Vec<KotlinValueParam>>> {
    let Some(file) = db.lookup_file(func.file(db)) else {
        return vec![None; members.len()];
    };
    let body = vlie_hir_queries::function_body(db, func);
    let ctx = InferenceContext::new(
        db,
        func,
        body,
        vlie_name_resolution::file_import_map(db, file),
    );
    members
        .iter()
        .map(|member| {
            let name = declared_name(&ctx, member.owner, member.index);
            effective_kotlin_parameters(&ctx, &name).map(|(params, _)| params)
        })
        .collect()
}

#[expect(
    clippy::too_many_arguments,
    reason = "the candidate and the call's written arguments, read once each"
)]
fn open_parameters<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
    params: &[KotlinValueParam],
    vararg_is_element: bool,
    written: &[ExprId<'db>],
    names: &[Option<smol_str::SmolStr>],
    types: &[Type<'db>],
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
    let vararg = params.iter().position(|p| p.is_vararg);
    (0..params.len())
        .filter(|&index| {
            ctx.db.unwind_if_revision_cancelled();
            if params[index].name.is_empty() {
                return false;
            }
            let mut all = names.to_vec();
            all.insert(position, Some(params[index].name.clone()));
            let Some(mut mapping) =
                vlie_item_tree::map_kotlin_call_args(&lenient, all.len(), &all, last_argument)
            else {
                return false;
            };
            mapping.remove(position);
            candidate
                .as_ref()
                .filter(|c| c.params.len() == params.len())
                .is_none_or(|c| {
                    fits::<Walk>(
                        ctx,
                        c.clone(),
                        vararg,
                        vararg_is_element,
                        &mapping,
                        written,
                        names,
                        types,
                    )
                })
        })
        .collect()
}

/// Whether the `written` arguments fit the parameters `mapping` puts them to.
#[expect(
    clippy::too_many_arguments,
    reason = "reuses precomputed vararg metadata, written argument names, and resolved types"
)]
fn fits<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    mut candidate: Candidate<'db>,
    vararg: Option<usize>,
    vararg_is_element: bool,
    mapping: &[Option<usize>],
    written: &[ExprId<'db>],
    names: &[Option<smol_str::SmolStr>],
    types: &[Type<'db>],
) -> bool {
    let anything = Type::new_error(ctx.db);
    candidate.params = mapping
        .iter()
        .enumerate()
        .map(|(arg_idx, param)| {
            let formal = match param {
                Some(index) => candidate.params.get(*index).copied(),
                None => vararg
                    .and_then(|index| candidate.params.get(index).copied())
                    .map(|formal| {
                        let element = if vararg_is_element {
                            formal
                        } else {
                            vlie_type_views::kotlin_view::array_element(ctx.db, ctx.view, formal)
                                .unwrap_or(formal)
                        };
                        let named = names.get(arg_idx).is_some_and(Option::is_some);
                        let spread =
                            matches!(ctx.bwsm.body.exprs[written[arg_idx]], Expr::Spread(_));
                        if named || spread {
                            vlie_type_views::kotlin_view::vararg_parameter(
                                ctx.db, ctx.view, element,
                            )
                        } else {
                            element
                        }
                    }),
            };
            // A type variable takes whatever inference solves it to.
            formal
                .filter(|ty| !ty.has_type_param(ctx.db))
                .unwrap_or(anything)
        })
        .collect();
    candidate.varargs = false;
    candidate.type_params = None;
    KotlinSelection::among::<Walk>(ctx, vec![candidate], types, written)
        .applicable_candidate()
        .is_some()
}
