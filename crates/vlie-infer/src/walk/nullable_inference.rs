// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin's choice between `T` and `T & Any` for a type argument.
//!
//! An argument of the type `T` passed for a parameter of the type `A?` says
//! only that `A` holds `T & Any`. kotlinc infers that type where the result
//! can widen it, `List<T & Any>`, and `T` itself where the result is
//! invariant or contravariant in `A`, `MutableList<T>`.

use rustc_hash::FxHashSet;
use vlie_salsa::TypeId;
use vlie_types::{Nullability, Type, TypeArg, TypeKind};

use crate::context::InferenceContext;
use crate::kotlin_view::{definitely_non_null, holds_null};

use super::candidate::OwnTypeParams;

/// Maximum number of distinct type nodes inspected by [`mentions`] or
/// [`needs_exact`] before returning `None` (unknown) so pathologically deep
/// or cyclic type graphs stay bounded without claiming a definite `false`.
const MAX_TYPE_VISIT_NODES: usize = 512;

/// Replace each `T & Any` of `solved`, what the call gives the type
/// parameters `own`, by `T` where the call's result `result` needs the exact
/// type. `given` is what the arguments and the target are: one that is a
/// `T & Any` itself keeps it.
pub(super) fn widen_to_type_variables<'db>(
    ctx: &InferenceContext<'db>,
    own: &OwnTypeParams<'db>,
    result: Type<'db>,
    given: &[Type<'db>],
    solved: &mut [Type<'db>],
) {
    for (index, solution) in solved.iter_mut().enumerate() {
        let Ok(param_index) = u16::try_from(index) else {
            continue;
        };
        let TypeKind::Intersection(parts) = solution.kind(ctx.db) else {
            continue;
        };
        let Some(&variable) = parts
            .iter()
            .find(|part| holds_null(ctx.db, ctx.view, **part))
        else {
            continue;
        };
        let takes_null = own.bounds.get(index).is_some_and(|bounds| {
            bounds.iter().all(|bound| {
                bound.nullability(ctx.db) == Nullability::Nullable
                    || holds_null(ctx.db, ctx.view, *bound)
            })
        });
        if takes_null
            && *solution == definitely_non_null(ctx.db, ctx.view, variable)
            && !given
                .iter()
                .any(|ty| mentions(ctx, *ty, *solution).unwrap_or(true))
            && needs_exact(ctx, result, own.owner, param_index).unwrap_or(false)
        {
            *solution = variable;
        }
    }
}

/// Whether `part` is `ty` or appears inside it, or `None` when the traversal
/// reaches [`MAX_TYPE_VISIT_NODES`] so callers can take the conservative path.
fn mentions<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>, part: Type<'db>) -> Option<bool> {
    let mut work = vec![ty];
    let mut seen = FxHashSet::default();
    let mut visited = 0usize;
    while let Some(cur) = work.pop() {
        if cur == part {
            return Some(true);
        }
        if !seen.insert(cur) {
            continue;
        }
        visited += 1;
        if visited > MAX_TYPE_VISIT_NODES {
            return None;
        }
        match cur.kind(ctx.db) {
            TypeKind::Applied { args, outer, .. } => {
                if let Some(outer) = outer {
                    work.push(*outer);
                }
                work.extend(args.iter().filter_map(TypeArg::inner));
            }
            TypeKind::Array(element) => work.push(*element),
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => {
                if let Some(r) = receiver {
                    work.push(*r);
                }
                work.extend(params.iter().copied());
                work.push(*ret);
            }
            TypeKind::Intersection(parts) => work.extend(parts.iter().copied()),
            TypeKind::Flexible { lower, upper } => {
                work.push(*lower);
                work.push(*upper);
            }
            TypeKind::Alias { expansion, .. } => work.push(*expansion),
            captured @ TypeKind::Captured { .. } => {
                work.extend(captured.capture_bounds());
            }
            _ => {}
        }
    }
    Some(false)
}

/// Whether `ty` has the type parameter `index` of `owner` in a position that
/// can't widen it, or `None` when the traversal reaches [`MAX_TYPE_VISIT_NODES`]
/// so callers can take the conservative path.
fn needs_exact<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    owner: TypeId<'db>,
    index: u16,
) -> Option<bool> {
    if !ty.has_type_param(ctx.db) {
        return Some(false);
    }
    let named = |ty: Type<'db>| ty.mentions_type_param(ctx.db, owner, index);
    let mut work = vec![ty];
    let mut seen = FxHashSet::default();
    let mut visited = 0usize;
    while let Some(cur) = work.pop() {
        if !cur.has_type_param(ctx.db) || !seen.insert(cur) {
            continue;
        }
        visited += 1;
        if visited > MAX_TYPE_VISIT_NODES {
            return None;
        }
        match cur.kind(ctx.db) {
            TypeKind::Applied { base, args, outer } => {
                if let Some(outer) = outer {
                    work.push(*outer);
                }
                let declared = vlie_hir::class_type_params(ctx.db, ctx.view, *base);
                for (position, arg) in args.iter().enumerate() {
                    let widens = match arg {
                        TypeArg::Covariant(_) => true,
                        TypeArg::Invariant(_) => declared
                            .get(position)
                            .is_some_and(|p| p.variance == vlie_def::Variance::Covariant),
                        _ => false,
                    };
                    if let Some(inner) = arg.inner() {
                        if widens {
                            work.push(inner);
                        } else if named(inner) {
                            return Some(true);
                        }
                    }
                }
            }
            TypeKind::Array(element) => {
                if named(*element) {
                    return Some(true);
                }
            }
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => {
                if receiver.iter().chain(params).any(|ty| named(*ty)) {
                    return Some(true);
                }
                work.push(*ret);
            }
            TypeKind::Intersection(parts) => work.extend(parts.iter().copied()),
            TypeKind::Flexible { lower, upper } => {
                work.push(*lower);
                work.push(*upper);
            }
            TypeKind::Alias { expansion, .. } => work.push(*expansion),
            _ => {}
        }
    }
    Some(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use smol_str::SmolStr;
    use vlie_hir::FunctionLoc;
    use vlie_resolve::import_map::file_import_map;
    use vlie_salsa::{DeclOrigin, FqName, TestDb};

    #[test]
    fn widens_through_outer_and_intersection_and_handles_deep_types() {
        let (mut db, sf) = TestDb::single_kotlin(
            r#"
            class Holder<T>
            class Outer<T> { inner class Inner }
            interface Serializable
            class MutableList<T>
            class ReadList<out T>
            fun f() {}
            "#,
        );
        db.seal_workspace();
        let db = db.db();
        let file_id = sf.file_id(db);
        let func = FunctionLoc::of_member(db, file_id, vlie_def::ItemLoc::top_level(5), 0);
        let bwsm = vlie_hir::function_body(db, func);
        let fim = file_import_map(db, sf);
        let ctx = InferenceContext::new(db, func, bwsm, fim);

        let holder = vlie_def::resolve_type_id(db, "", "Holder").expect("Holder resolves");
        let outer_id = vlie_def::resolve_type_id(db, "", "Outer").expect("Outer resolves");
        let inner_id = TypeId::new(
            db,
            DeclOrigin::Source(file_id),
            FqName::from_segments("", &["Outer", "Inner"]),
        );
        let serializable =
            vlie_def::resolve_type_id(db, "", "Serializable").expect("Serializable resolves");
        let mutable_list =
            vlie_def::resolve_type_id(db, "", "MutableList").expect("MutableList resolves");
        let read_list = vlie_def::resolve_type_id(db, "", "ReadList").expect("ReadList resolves");

        let callee_owner = TypeId::new(
            db,
            DeclOrigin::Bytecode,
            FqName::from_segments("", &["Callee"]),
        );
        let variable = Type::new(
            db,
            TypeKind::TypeParam {
                owner: holder,
                index: 0,
            },
            Nullability::NotNull,
        );
        let dnn = definitely_non_null(db, ctx.view, variable);
        let param_a = Type::new(
            db,
            TypeKind::TypeParam {
                owner: callee_owner,
                index: 0,
            },
            Nullability::NotNull,
        );
        let own = OwnTypeParams {
            owner: callee_owner,
            names: Box::new([SmolStr::new_static("A")]),
            bounds: vec![vec![]],
            rigid_params: None,
        };

        // `Outer<A>.Inner` requires exact `A` via `Applied::outer`, so `T & Any` widens to `T`.
        let outer_a = Type::new(
            db,
            TypeKind::Applied {
                base: outer_id,
                args: Box::new([TypeArg::Invariant(param_a)]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let outer_a_inner = Type::new(
            db,
            TypeKind::Applied {
                base: inner_id,
                args: Box::new([]),
                outer: Some(outer_a),
            },
            Nullability::NotNull,
        );
        let mut solved = [dnn];
        widen_to_type_variables(&ctx, &own, outer_a_inner, &[], &mut solved);
        assert_eq!(
            solved[0], variable,
            "Outer<A>.Inner must widen T & Any to T"
        );

        // `given` containing `Outer<T & Any>.Inner` suppresses widening via `mentions` on `outer`.
        let outer_dnn = Type::new(
            db,
            TypeKind::Applied {
                base: outer_id,
                args: Box::new([TypeArg::Invariant(dnn)]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let outer_dnn_inner = Type::new(
            db,
            TypeKind::Applied {
                base: inner_id,
                args: Box::new([]),
                outer: Some(outer_dnn),
            },
            Nullability::NotNull,
        );
        let mut solved = [dnn];
        widen_to_type_variables(&ctx, &own, outer_a_inner, &[outer_dnn_inner], &mut solved);
        assert_eq!(
            solved[0], dnn,
            "given Outer<T & Any>.Inner must keep T & Any"
        );

        // `MutableList<A> & Serializable` requires exact `A` via `Intersection`.
        let ml_a = Type::new(
            db,
            TypeKind::Applied {
                base: mutable_list,
                args: Box::new([TypeArg::Invariant(param_a)]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let ser_ty = Type::new(
            db,
            TypeKind::Applied {
                base: serializable,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let intersection_res = Type::new(
            db,
            TypeKind::Intersection(Box::new([ml_a, ser_ty])),
            Nullability::NotNull,
        );
        let mut solved = [dnn];
        widen_to_type_variables(&ctx, &own, intersection_res, &[], &mut solved);
        assert_eq!(
            solved[0], variable,
            "MutableList<A> & Serializable must widen T & Any to T"
        );

        // Deeply nested types stay stack-safe, report unknown at the visit cap,
        // and cause `widen_to_type_variables` to stay conservative.
        let mut deep_covariant = param_a;
        let mut deep_array = dnn;
        for _ in 0..700 {
            deep_covariant = Type::new(
                db,
                TypeKind::Applied {
                    base: read_list,
                    args: Box::new([TypeArg::Invariant(deep_covariant)]),
                    outer: None,
                },
                Nullability::NotNull,
            );
            deep_array = Type::new(db, TypeKind::Array(deep_array), Nullability::NotNull);
        }
        assert_eq!(needs_exact(&ctx, deep_covariant, callee_owner, 0), None);
        assert_eq!(mentions(&ctx, deep_array, dnn), None);
        let mut solved = [dnn];
        widen_to_type_variables(&ctx, &own, outer_a_inner, &[deep_array], &mut solved);
        assert_eq!(
            solved[0], dnn,
            "capped `mentions` must conservatively keep T & Any"
        );
    }
}
