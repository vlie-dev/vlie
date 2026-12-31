// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Evaluation-step transitions for the heap-backed Kotlin captured-type
//! approximator (`capture/mod.rs`).

use vlie_def::{ClassViewKey, Variance};
use vlie_salsa::{Db, TypeId};
use vlie_types::{Type, TypeArg, TypeKind};

use super::{
    ApproxDirection, ApproximationTargets, MAX_APPROX_DEPTH, Step, combine_nullability,
    is_active_placeholder, kotlin_any_nullable, nothing_with_nullability,
};

#[expect(
    clippy::too_many_arguments,
    reason = "internal state-machine step helper operating on explicit traversal stacks"
)]
pub(super) fn eval_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
    dir: ApproxDirection,
    capture_depth: usize,
    targets: ApproximationTargets,
    active_self: &mut Vec<(TypeId<'db>, u16)>,
    active_anon: &mut Vec<TypeId<'db>>,
    values: &mut Vec<(Type<'db>, bool)>,
    stack: &mut Vec<Step<'db>>,
) {
    match ty.kind(db) {
        TypeKind::TypeParam { .. } if is_active_placeholder(db, ty, active_self) => {
            let approx = match dir {
                ApproxDirection::ToSupertype => combine_nullability(
                    db,
                    view,
                    ty.nullability(db),
                    kotlin_any_nullable(db, view),
                    dir,
                ),
                ApproxDirection::ToSubtype => nothing_with_nullability(db, ty.nullability(db)),
            };
            values.push((approx, true));
        }
        TypeKind::Captured {
            owner,
            index,
            upper,
            lower,
            ..
        } => {
            let cap_null = ty.nullability(db);
            match dir {
                ApproxDirection::ToSupertype => {
                    if capture_depth >= MAX_APPROX_DEPTH || active_self.contains(&(*owner, *index))
                    {
                        values.push((
                            combine_nullability(
                                db,
                                view,
                                cap_null,
                                kotlin_any_nullable(db, view),
                                dir,
                            ),
                            true,
                        ));
                    } else {
                        active_self.push((*owner, *index));
                        stack.push(Step::FinishCaptured { cap_null, dir });
                        stack.push(Step::Eval {
                            ty: *upper,
                            dir,
                            capture_depth: capture_depth + 1,
                        });
                    }
                }
                ApproxDirection::ToSubtype => {
                    let Some(lower) = lower else {
                        values.push((nothing_with_nullability(db, cap_null), true));
                        return;
                    };
                    if capture_depth >= MAX_APPROX_DEPTH || active_self.contains(&(*owner, *index))
                    {
                        values.push((nothing_with_nullability(db, cap_null), true));
                    } else {
                        active_self.push((*owner, *index));
                        stack.push(Step::FinishCaptured { cap_null, dir });
                        stack.push(Step::Eval {
                            ty: *lower,
                            dir,
                            capture_depth: capture_depth + 1,
                        });
                    }
                }
            }
        }
        TypeKind::Applied { base, .. }
            if targets == ApproximationTargets::Declaration
                && matches!(
                    base.origin_ref(db),
                    vlie_salsa::DeclOrigin::Anonymous { .. }
                ) =>
        {
            match dir {
                ApproxDirection::ToSubtype => {
                    values.push((nothing_with_nullability(db, ty.nullability(db)), true));
                }
                ApproxDirection::ToSupertype => {
                    if active_anon.contains(base) {
                        values.push((
                            combine_nullability(
                                db,
                                view,
                                ty.nullability(db),
                                kotlin_any_nullable(db, view),
                                dir,
                            ),
                            true,
                        ));
                    } else if let Some(bound) =
                        crate::supertypes::anonymous_declaration_supertype(db, view, *base)
                    {
                        active_anon.push(*base);
                        stack.push(Step::FinishAnonymous {
                            nullability: ty.nullability(db),
                            dir,
                        });
                        stack.push(Step::Eval {
                            ty: bound,
                            dir,
                            capture_depth,
                        });
                    } else {
                        values.push((ty, false));
                    }
                }
            }
        }
        TypeKind::Applied { base, args, outer } => {
            let params = vlie_hir::class_type_params(db, view, *base);
            stack.push(Step::FinishApplied {
                orig: ty,
                base: *base,
                arg_count: args.len(),
                has_outer: outer.is_some(),
                nullability: ty.nullability(db),
            });
            for (pos, arg) in args.iter().enumerate().rev() {
                let declared = params
                    .get(pos)
                    .map_or(Variance::Invariant, |tp| tp.variance);
                stack.push(Step::EvalArg {
                    arg: arg.clone(),
                    declared,
                    dir,
                    capture_depth,
                });
            }
            if let Some(outer) = outer {
                stack.push(Step::Eval {
                    ty: *outer,
                    dir,
                    capture_depth,
                });
            }
        }
        TypeKind::Array(elem) => {
            stack.push(Step::FinishArray {
                orig: ty,
                nullability: ty.nullability(db),
            });
            stack.push(Step::Eval {
                ty: *elem,
                dir,
                capture_depth,
            });
        }
        TypeKind::Function {
            receiver,
            params,
            ret,
            suspend,
        } => {
            let flipped = dir.flip();
            stack.push(Step::FinishFunction {
                orig: ty,
                has_receiver: receiver.is_some(),
                param_count: params.len(),
                suspend: *suspend,
                nullability: ty.nullability(db),
            });
            stack.push(Step::Eval {
                ty: *ret,
                dir,
                capture_depth,
            });
            for param in params.iter().rev() {
                stack.push(Step::Eval {
                    ty: *param,
                    dir: flipped,
                    capture_depth,
                });
            }
            if let Some(receiver) = receiver {
                stack.push(Step::Eval {
                    ty: *receiver,
                    dir: flipped,
                    capture_depth,
                });
            }
        }
        TypeKind::Intersection(parts) => {
            stack.push(Step::FinishIntersection {
                orig: ty,
                count: parts.len(),
                nullability: ty.nullability(db),
            });
            for part in parts.iter().rev() {
                stack.push(Step::Eval {
                    ty: *part,
                    dir,
                    capture_depth,
                });
            }
        }
        TypeKind::Flexible { lower, upper } => {
            stack.push(Step::FinishFlexible {
                orig: ty,
                nullability: ty.nullability(db),
            });
            stack.push(Step::Eval {
                ty: *upper,
                dir,
                capture_depth,
            });
            stack.push(Step::Eval {
                ty: *lower,
                dir,
                capture_depth,
            });
        }
        TypeKind::Alias { expansion, .. } => {
            stack.push(Step::FinishAlias {
                orig: ty,
                expansion: *expansion,
                dir,
            });
            stack.push(Step::Eval {
                ty: *expansion,
                dir,
                capture_depth,
            });
        }
        _ => values.push((ty, false)),
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal state-machine step helper operating on explicit traversal stacks"
)]
pub(super) fn eval_type_arg<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    arg: &TypeArg<'db>,
    declared: Variance,
    dir: ApproxDirection,
    capture_depth: usize,
    active_self: &[(TypeId<'db>, u16)],
    arg_values: &mut Vec<(Option<TypeArg<'db>>, bool)>,
    stack: &mut Vec<Step<'db>>,
) {
    match arg {
        TypeArg::Star => arg_values.push((Some(TypeArg::Star), false)),
        &TypeArg::Covariant(inner) => {
            if is_active_placeholder(db, inner, active_self) {
                let next = match dir {
                    ApproxDirection::ToSupertype => TypeArg::Star,
                    ApproxDirection::ToSubtype => {
                        TypeArg::Covariant(nothing_with_nullability(db, inner.nullability(db)))
                    }
                };
                arg_values.push((Some(next), true));
            } else {
                stack.push(Step::FinishArgCovariant);
                stack.push(Step::Eval {
                    ty: inner,
                    dir,
                    capture_depth,
                });
            }
        }
        &TypeArg::Contravariant(inner) => {
            if is_active_placeholder(db, inner, active_self) {
                let next = match dir {
                    ApproxDirection::ToSupertype => TypeArg::Star,
                    ApproxDirection::ToSubtype => {
                        TypeArg::Contravariant(kotlin_any_nullable(db, view))
                    }
                };
                arg_values.push((Some(next), true));
            } else {
                stack.push(Step::FinishArgContravariant { dir });
                stack.push(Step::Eval {
                    ty: inner,
                    dir: dir.flip(),
                    capture_depth,
                });
            }
        }
        &TypeArg::Invariant(inner) => match declared {
            Variance::Covariant => {
                if is_active_placeholder(db, inner, active_self) {
                    let next = match dir {
                        ApproxDirection::ToSupertype => TypeArg::Star,
                        ApproxDirection::ToSubtype => {
                            TypeArg::Invariant(nothing_with_nullability(db, inner.nullability(db)))
                        }
                    };
                    arg_values.push((Some(next), true));
                } else {
                    stack.push(Step::FinishArgInvariantDirect);
                    stack.push(Step::Eval {
                        ty: inner,
                        dir,
                        capture_depth,
                    });
                }
            }
            Variance::Contravariant => {
                if is_active_placeholder(db, inner, active_self) {
                    let next = match dir {
                        // A recursively bounded argument is existential.
                        // Its contravariant supertype has a star projection,
                        // whose lower bound is Nothing and whose own upper
                        // bound remains recursive for subsequent capture.
                        ApproxDirection::ToSupertype => TypeArg::Star,
                        ApproxDirection::ToSubtype => {
                            TypeArg::Invariant(kotlin_any_nullable(db, view))
                        }
                    };
                    arg_values.push((Some(next), true));
                } else {
                    stack.push(Step::FinishArgInvariantDirect);
                    stack.push(Step::Eval {
                        ty: inner,
                        dir: dir.flip(),
                        capture_depth,
                    });
                }
            }
            Variance::Invariant => {
                if is_active_placeholder(db, inner, active_self) {
                    match dir {
                        ApproxDirection::ToSupertype => {
                            arg_values.push((Some(TypeArg::Star), true));
                        }
                        ApproxDirection::ToSubtype => arg_values.push((None, true)),
                    }
                } else {
                    match dir {
                        ApproxDirection::ToSupertype => {
                            if matches!(inner.kind(db), TypeKind::Captured { lower: Some(_), .. }) {
                                stack.push(Step::FinishArgInvariantCapturedLower {
                                    inner,
                                    capture_depth,
                                });
                                stack.push(Step::Eval {
                                    ty: inner,
                                    dir: ApproxDirection::ToSubtype,
                                    capture_depth,
                                });
                            } else {
                                stack.push(Step::FinishArgInvariantSupertype { orig: inner });
                                stack.push(Step::Eval {
                                    ty: inner,
                                    dir: ApproxDirection::ToSupertype,
                                    capture_depth,
                                });
                            }
                        }
                        ApproxDirection::ToSubtype => {
                            stack.push(Step::FinishArgInvariantSubtype { orig: inner });
                            stack.push(Step::Eval {
                                ty: inner,
                                dir: ApproxDirection::ToSupertype,
                                capture_depth,
                            });
                        }
                    }
                }
            }
        },
    }
}
