// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Evaluation-step transitions for the heap-backed Kotlin captured-type
//! approximator (`capture/mod.rs`).

use vlie_item_tree::Variance;
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use super::{
    ApproxDirection, ApproximationTargets, Approximator, ArgPosition, MAX_APPROX_DEPTH, Step,
    is_anonymous, kotlin_any_nullable, nothing_with_nullability,
};

impl<'db> Approximator<'db> {
    /// Whether `ty` is a capture whose bound is being approximated, at any
    /// nullability.
    fn is_active(&self, ty: Type<'db>) -> bool {
        matches!(ty.kind(self.db), TypeKind::Captured { .. })
            && self
                .active
                .iter()
                .any(|(capture, _)| capture.kind(self.db) == ty.kind(self.db))
    }

    /// The type on the side of `dir` that every type of nullability
    /// `nullability` is a subtype or a supertype of.
    fn extreme(&self, nullability: Nullability, dir: ApproxDirection) -> Type<'db> {
        match dir {
            ApproxDirection::ToSupertype => kotlin_any_nullable(self.db, self.view),
            ApproxDirection::ToSubtype => nothing_with_nullability(self.db, nullability),
        }
    }

    /// The bound of the capture `ty` a type on the side of `dir` is found
    /// from: `None` where it has none, leads back to itself or is nested too
    /// deep.
    fn bound_to_unfold(&self, ty: Type<'db>, dir: ApproxDirection) -> Option<Type<'db>> {
        if self.active.len() >= MAX_APPROX_DEPTH || self.is_active(ty) {
            return None;
        }
        match ty.kind(self.db) {
            TypeKind::Captured { lower, .. } if dir == ApproxDirection::ToSubtype => *lower,
            // The capture itself and its siblings stand in the bound without
            // the `?` this occurrence of it has.
            _ if ty.nullability(self.db) == Nullability::Nullable => ty
                .with_top_nullability(self.db, Nullability::NotNull)
                .captured_upper(self.db),
            _ => ty.captured_upper(self.db),
        }
    }

    pub(super) fn eval_type(&mut self, ty: Type<'db>, dir: ApproxDirection) {
        let db = self.db;
        let nullability = ty.nullability(db);
        match ty.kind(db) {
            TypeKind::Captured { .. } => {
                let Some(bound) = self.bound_to_unfold(ty, dir) else {
                    self.types.push((self.extreme(nullability, dir), true));
                    return;
                };
                self.active.push((ty, std::mem::take(&mut self.memo)));
                self.steps.push(Step::FinishBound { nullability, dir });
                self.steps.push(Step::LeaveCapture);
                self.steps.push(Step::Eval { ty: bound, dir });
            }
            TypeKind::Applied { base, .. }
                if self.targets == ApproximationTargets::Declaration && is_anonymous(db, *base) =>
            {
                if dir == ApproxDirection::ToSubtype {
                    self.types.push((self.extreme(nullability, dir), true));
                } else if let Some(bound) =
                    vlie_type_hierarchy::supertypes::anonymous_declaration_supertype(
                        db, self.view, *base,
                    )
                {
                    self.steps.push(Step::FinishBound { nullability, dir });
                    self.steps.push(Step::Eval { ty: bound, dir });
                } else {
                    self.types.push((ty, false));
                }
            }
            TypeKind::Applied { base, args, outer } => {
                let params = vlie_hir_queries::class_type_params(db, self.view, *base);
                self.steps.push(Step::FinishApplied {
                    orig: ty,
                    base: *base,
                    arg_count: args.len(),
                    has_outer: outer.is_some(),
                });
                for (pos, arg) in args.iter().enumerate().rev() {
                    let declared = params
                        .get(pos)
                        .map_or(Variance::Invariant, |tp| tp.variance);
                    self.steps.push(Step::EvalArg {
                        arg: arg.clone(),
                        declared,
                        dir,
                    });
                }
                self.eval_later(*outer, dir);
            }
            TypeKind::Array(elem) => {
                self.steps.push(Step::FinishArray { orig: ty });
                self.eval_later([*elem], dir);
            }
            TypeKind::Function {
                receiver,
                params,
                ret,
                suspend,
            } => {
                self.steps.push(Step::FinishFunction {
                    orig: ty,
                    has_receiver: receiver.is_some(),
                    param_count: params.len(),
                    suspend: *suspend,
                });
                self.eval_later([*ret], dir);
                self.eval_later(params.iter().copied().rev(), dir.flip());
                self.eval_later(*receiver, dir.flip());
            }
            TypeKind::Intersection(parts) => {
                self.steps.push(Step::FinishIntersection {
                    orig: ty,
                    count: parts.len(),
                });
                self.eval_later(parts.iter().copied().rev(), dir);
            }
            TypeKind::Flexible { lower, upper } => {
                self.steps.push(Step::FinishFlexible { orig: ty });
                self.eval_later([*upper, *lower], dir);
            }
            _ => self.types.push((ty, false)),
        }
    }

    /// Approximates `types` before the steps already waiting, the last first.
    fn eval_later(&mut self, types: impl IntoIterator<Item = Type<'db>>, dir: ApproxDirection) {
        let steps = types.into_iter().map(|ty| Step::Eval { ty, dir });
        self.steps.extend(steps);
    }

    pub(super) fn eval_type_arg(
        &mut self,
        arg: &TypeArg<'db>,
        declared: Variance,
        dir: ApproxDirection,
    ) {
        let Some(inner) = arg.inner() else {
            self.args.push((Some(TypeArg::Star), false));
            return;
        };
        // A recursively bounded argument is existential. Its supertype has a
        // star projection, whose lower bound is Nothing and whose own upper
        // bound remains recursive for subsequent capture.
        if dir == ApproxDirection::ToSupertype && self.is_active(inner) {
            self.args.push((Some(TypeArg::Star), true));
            return;
        }
        let captured = matches!(inner.kind(self.db), TypeKind::Captured { .. });
        let has_lower = matches!(
            inner.kind(self.db),
            TypeKind::Captured { lower: Some(_), .. }
        );
        let (position, inner_dir) = match (arg, declared) {
            (TypeArg::Covariant(_), _) => (ArgPosition::Covariant, dir),
            (TypeArg::Contravariant(_), _) => (ArgPosition::Contravariant { dir }, dir.flip()),
            (_, Variance::Covariant) => (ArgPosition::DeclaredVariance, dir),
            (_, Variance::Contravariant) => (ArgPosition::DeclaredVariance, dir.flip()),
            (_, Variance::Invariant) if dir == ApproxDirection::ToSubtype => {
                (ArgPosition::InvariantSubtype, ApproxDirection::ToSupertype)
            }
            (_, Variance::Invariant) if has_lower => (
                ArgPosition::InvariantCapturedLower { capture: inner },
                ApproxDirection::ToSubtype,
            ),
            (_, Variance::Invariant) => (
                ArgPosition::InvariantSupertype { captured },
                ApproxDirection::ToSupertype,
            ),
        };
        self.steps.push(Step::FinishArg(position));
        self.steps.push(Step::Eval {
            ty: inner,
            dir: inner_dir,
        });
    }
}
