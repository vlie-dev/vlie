// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which parameters the argument being typed in a Kotlin call may name,
//! read by completion through the same argument mapping and applicability
//! that resolve the call.

use rowan::TextRange;
use vlie_def::{KotlinValueParam, LastArgument};
use vlie_hir::{Expr, ExprId, FunctionLoc, InferenceResult, MemberId};
use vlie_resolve::ResolvedName;
use vlie_salsa::{Db, DeclOrigin, TypeId};
use vlie_types::{InferTy, Type};

use crate::context::InferenceContext;

use super::candidate::{Candidate, Site};
use super::kotlin_call::{KotlinSelection, effective_kotlin_parameters};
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
    let last_argument = super::call::last_argument_of(&ctx, expr);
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
                open_parameters(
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
    let body = vlie_hir::function_body(db, func);
    let ctx = InferenceContext::new(db, func, body, vlie_resolve::file_import_map(db, file));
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
fn open_parameters<'db>(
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
                vlie_def::map_kotlin_call_args(&lenient, all.len(), &all, last_argument)
            else {
                return false;
            };
            mapping.remove(position);
            candidate
                .as_ref()
                .filter(|c| c.params.len() == params.len())
                .is_none_or(|c| {
                    fits(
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
fn fits<'db>(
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
                            crate::kotlin_view::array_element(ctx.db, ctx.view, formal)
                                .unwrap_or(formal)
                        };
                        let named = names.get(arg_idx).is_some_and(Option::is_some);
                        let spread =
                            matches!(ctx.bwsm.body.exprs[written[arg_idx]], Expr::Spread(_));
                        if named || spread {
                            crate::kotlin_view::vararg_parameter(ctx.db, ctx.view, element)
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
    KotlinSelection::among(ctx, vec![candidate], types, written)
        .applicable_candidate()
        .is_some()
}

#[cfg(test)]
mod tests {
    use vlie_hir::{Expr, FunctionLoc};
    use vlie_salsa::TestDb;

    fn call_and_placeholder<'db>(
        db: &'db dyn vlie_salsa::Db,
        func: FunctionLoc<'db>,
        method_name: &str,
    ) -> (vlie_hir::ExprId<'db>, rowan::TextRange) {
        let bwsm = vlie_hir::function_body(db, func);
        let base = vlie_hir::body_base_offset(db, func);
        for (id, expr) in bwsm.body.exprs.iter() {
            if let Expr::Call {
                method_name: name,
                args,
                ..
            } = expr
                && name.as_str() == method_name
            {
                let placeholder = *args.last().expect("placeholder argument");
                let range = bwsm.source_map.expr_range_at(placeholder, base);
                return (id, range);
            }
        }
        panic!("no call to '{method_name}' found in test function");
    }

    fn member_slot<'db>(
        db: &'db dyn vlie_salsa::Db,
        file_id: vlie_common::FileId,
        class_name: &str,
        method_name: &str,
    ) -> (vlie_salsa::TypeId<'db>, u32) {
        let view = vlie_def::ClassViewKey::of_file(db, file_id);
        let tid = vlie_def::resolve_type_id_in_view(db, view, "", class_name)
            .expect("test class resolved");
        let decl = vlie_def::type_decl_in(db, view, tid);
        let member_index = decl
            .members(db)
            .iter()
            .find(|m| m.name.as_str() == method_name)
            .expect("test method resolved")
            .member_index;
        (tid, member_index)
    }

    #[test]
    fn kotlin_nameable_parameters_source_vararg_named_and_positional() {
        let mut db = TestDb::new();
        let (_, file_id) = db.add_kotlin(
            "class Api {
                 fun takes(vararg xs: Int, tail: String = \"\") {}
             }
             fun positional(api: Api, cur: Int) {
                 api.takes(1, 2, cur)
             }
             fun namedVararg(api: Api, arr: IntArray, cur: Int) {
                 api.takes(xs = arr, cur)
             }
             fun wrongPositional(api: Api, cur: Int) {
                 api.takes(\"bad\", cur)
             }",
        );
        db.seal_workspace();
        let db_ref = db.db();
        let candidate = member_slot(db_ref, file_id, "Api", "takes");

        let pos_fn = FunctionLoc::of_member(db_ref, file_id, vlie_def::ItemLoc::top_level(1), 0);
        let (pos_call, pos_typed) = call_and_placeholder(db_ref, pos_fn, "takes");
        assert_eq!(
            crate::kotlin_nameable_parameters(db_ref, pos_fn, pos_call, &[candidate], pos_typed),
            Some(vec![vec![1]]),
            "positional vararg elements should leave `tail` nameable"
        );

        let named_fn = FunctionLoc::of_member(db_ref, file_id, vlie_def::ItemLoc::top_level(2), 0);
        let (named_call, named_typed) = call_and_placeholder(db_ref, named_fn, "takes");
        assert_eq!(
            crate::kotlin_nameable_parameters(
                db_ref,
                named_fn,
                named_call,
                &[candidate],
                named_typed
            ),
            Some(vec![vec![1]]),
            "named vararg taking IntArray should fit and leave `tail` nameable"
        );

        let bad_fn = FunctionLoc::of_member(db_ref, file_id, vlie_def::ItemLoc::top_level(3), 0);
        let (bad_call, bad_typed) = call_and_placeholder(db_ref, bad_fn, "takes");
        assert_eq!(
            crate::kotlin_nameable_parameters(db_ref, bad_fn, bad_call, &[candidate], bad_typed),
            Some(vec![vec![]]),
            "wrongly typed positional vararg argument should reject candidate"
        );
    }

    #[test]
    fn kotlin_nameable_parameters_mixed_named_and_positional() {
        let mut db = TestDb::new();
        let (_, file_id) = db.add_kotlin(
            "class Api {
                 fun mixed(a: Int, b: String, c: Boolean = false) {}
             }
             fun afterPositional(api: Api, cur: Int) {
                 api.mixed(1, cur)
             }
             fun afterPositionalAndNamed(api: Api, cur: Int) {
                 api.mixed(1, c = true, cur)
             }
             fun afterNamed(api: Api, cur: Int) {
                 api.mixed(b = \"hi\", cur)
             }
             fun wrongType(api: Api, cur: Int) {
                 api.mixed(\"bad\", cur)
             }",
        );
        db.seal_workspace();
        let db_ref = db.db();
        let candidate = member_slot(db_ref, file_id, "Api", "mixed");

        let f1 = FunctionLoc::of_member(db_ref, file_id, vlie_def::ItemLoc::top_level(1), 0);
        let (c1, t1) = call_and_placeholder(db_ref, f1, "mixed");
        assert_eq!(
            crate::kotlin_nameable_parameters(db_ref, f1, c1, &[candidate], t1),
            Some(vec![vec![1, 2]])
        );

        let f2 = FunctionLoc::of_member(db_ref, file_id, vlie_def::ItemLoc::top_level(2), 0);
        let (c2, t2) = call_and_placeholder(db_ref, f2, "mixed");
        assert_eq!(
            crate::kotlin_nameable_parameters(db_ref, f2, c2, &[candidate], t2),
            Some(vec![vec![1]])
        );

        let f3 = FunctionLoc::of_member(db_ref, file_id, vlie_def::ItemLoc::top_level(3), 0);
        let (c3, t3) = call_and_placeholder(db_ref, f3, "mixed");
        assert_eq!(
            crate::kotlin_nameable_parameters(db_ref, f3, c3, &[candidate], t3),
            Some(vec![vec![0, 2]])
        );

        let f4 = FunctionLoc::of_member(db_ref, file_id, vlie_def::ItemLoc::top_level(4), 0);
        let (c4, t4) = call_and_placeholder(db_ref, f4, "mixed");
        assert_eq!(
            crate::kotlin_nameable_parameters(db_ref, f4, c4, &[candidate], t4),
            Some(vec![vec![]])
        );
    }
}
