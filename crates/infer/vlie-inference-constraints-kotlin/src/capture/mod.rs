// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K2 captured-type approximation inside the Kotlin constraint solver.
//!
//! Mirrors K2's `AbstractTypeApproximator` and `ResultTypeResolver`:
//! approximates [`TypeKind::Captured`] values in a resolved variable's type
//! to their approximating supertype or subtype by position, keeping the
//! captured type whenever approximation would introduce a contradiction on
//! the variable's bounds, dependent constraints, or pending fork points.
//!
//! Structural traversal runs on an explicit heap-backed post-order stack
//! (`REQ-9889`) while nested capture-bound unfolding is bounded independently
//! by `MAX_APPROX_DEPTH` and a guard over the captures being unfolded.

mod contradiction;
mod step;

use rustc_hash::FxHashMap;
use vlie_declaration_index::ClassViewKey;
use vlie_item_tree::Variance;
use vlie_salsa::{Db, TypeId, WellKnownType};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use crate::ground::kotlin_nullable;
use crate::resolution::resolved_from_upper_bounds;
use crate::self_type::is_self_type;
use vlie_inference_constraints::{InferVar, InferenceSession};

/// Maximum nesting depth when unfolding nested captured-type bounds during
/// approximation, matching K2's `AbstractTypeApproximator` depth limit so
/// deeply nested captures terminate without exponential growth (`REQ-9889`).
const MAX_APPROX_DEPTH: usize = 4;

/// Direction in which captured types are approximated relative to the original
/// type.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
enum ApproxDirection {
    /// Produce a supertype `T_sup` such that `T <: T_sup`.
    ToSupertype,
    /// Produce a subtype `T_sub` such that `T_sub <: T`.
    ToSubtype,
}

impl ApproxDirection {
    fn flip(self) -> Self {
        match self {
            Self::ToSupertype => Self::ToSubtype,
            Self::ToSubtype => Self::ToSupertype,
        }
    }
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum ApproximationTargets {
    Captures,
    Declaration,
}

/// Approximate anonymous classes that cannot be exposed in a non-local
/// declaration's inferred type, using the same variance-aware walk as
/// captured types.
pub(super) fn approximate_declaration<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    let exposable = vlie_type_views::kotlin_view::type_graph_all(
        db,
        ty,
        |part, _| !matches!(part.kind(db), TypeKind::Applied { base, .. } if is_anonymous(db, *base)),
    );
    if exposable {
        return ty;
    }
    approximate_type(
        db,
        view,
        ty,
        ApproxDirection::ToSupertype,
        ApproximationTargets::Declaration,
    )
}

fn is_anonymous<'db>(db: &'db dyn Db, class: TypeId<'db>) -> bool {
    matches!(
        class.origin_ref(db),
        vlie_salsa::DeclOrigin::Anonymous { .. }
    )
}

/// Approximates any [`TypeKind::Captured`] occurrences in `t` for `var` in
/// `sess`, following K2's position-sensitive approximation rules, and keeps
/// `t` unchanged if the approximation would introduce a contradiction against
/// `var`'s bounds, dependent constraints, or pending fork points.
///
/// `var` has no equality bound: `KotlinPolicy::approximate` keeps the type an
/// equality gives, captured types included.
pub(super) fn approximate_captured_type<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
    t: Type<'db>,
) -> Type<'db> {
    if !contains_captured(db, t) {
        return t;
    }
    let direction = if !resolved_from_upper_bounds(db, sess, var) {
        ApproxDirection::ToSupertype
    } else if is_self_type(db, sess.view, t) {
        // K2's `ResultTypeResolver` keeps an upper bound with a self type: the
        // capture of `Self<*>` is the type that `Self` promises.
        return t;
    } else {
        ApproxDirection::ToSubtype
    };
    let candidate = approximate_type(db, sess.view, t, direction, ApproximationTargets::Captures);
    if contradiction::approximation_introduces_contradiction(db, sess, var, t, candidate) {
        return t;
    }
    candidate
}

/// Approximates any [`TypeKind::Captured`] occurrences in `ty` unconditionally
/// toward its supertype (`approx_to_super == true`) or subtype (`false`), used
/// at call exit and when inspecting `@OnlyInputTypes` bounds.
pub(super) fn approximate_captures<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
    approx_to_super: bool,
) -> Type<'db> {
    if !contains_captured(db, ty) {
        return ty;
    }
    let dir = if approx_to_super {
        ApproxDirection::ToSupertype
    } else {
        ApproxDirection::ToSubtype
    };
    approximate_type(db, view, ty, dir, ApproximationTargets::Captures)
}

/// Whether `ty` is or contains a [`TypeKind::Captured`] at any depth, checked
/// iteratively for stack safety (`REQ-9889`).
fn contains_captured<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    !vlie_type_views::kotlin_view::type_graph_all(db, ty, |part, _| {
        !matches!(part.kind(db), TypeKind::Captured { .. })
    })
}

fn kotlin_any_nullable<'db>(db: &'db dyn Db, view: ClassViewKey<'db>) -> Type<'db> {
    vlie_type_views::kotlin_view::builtin(db, view, "Any").or_null(db)
}

fn nothing_with_nullability<'db>(db: &'db dyn Db, nullability: Nullability) -> Type<'db> {
    let null = if nullability == Nullability::Nullable {
        Nullability::Nullable
    } else {
        Nullability::NotNull
    };
    Type::new_never(db, null)
}

fn is_unbounded_top<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    ty.is_bare(db, WellKnownType::JavaLangObject)
        || (ty.is_bare(db, WellKnownType::KotlinAny) && ty.nullability(db) == Nullability::Nullable)
}

fn is_non_null_any<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    ty.is_bare(db, WellKnownType::KotlinAny) && ty.nullability(db) == Nullability::NotNull
}

/// `bound`, the approximation of a type of nullability `nullability`, with the
/// null that type holds.
fn combine_nullability<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    nullability: Nullability,
    bound: Type<'db>,
    dir: ApproxDirection,
) -> Type<'db> {
    match nullability {
        Nullability::Nullable => kotlin_nullable(db, view, bound),
        Nullability::Unknown
            if dir == ApproxDirection::ToSupertype
                && bound.nullability(db) == Nullability::NotNull =>
        {
            bound.with_top_nullability(db, Nullability::Unknown)
        }
        _ => bound,
    }
}

/// The intersection `orig` with its components approximated to `parts`.
fn intersect<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    orig: Type<'db>,
    parts: Vec<Type<'db>>,
) -> Type<'db> {
    let nullability = orig.nullability(db);
    // Intersecting with bottom is bottom, even if several independently
    // approximated components collapse to it.
    if parts.iter().any(|part| part.is_nothing(db)) {
        return nothing_with_nullability(db, nullability);
    }
    if nullability == Nullability::NotNull
        && let [first, second] = parts[..]
    {
        for (part, other) in [(first, second), (second, first)] {
            if is_non_null_any(db, other) {
                return vlie_type_hierarchy::kotlin_nullability::non_null(db, view, part);
            }
        }
    }
    Type::new(
        db,
        TypeKind::Intersection(parts.into_boxed_slice()),
        nullability,
    )
}

/// A type and whether approximation changed it.
type Approximated<'db> = (Type<'db>, bool);

/// The approximations found so far, which hold while the same captures are
/// being unfolded.
type Memo<'db> = FxHashMap<(Type<'db>, ApproxDirection), Approximated<'db>>;

/// One heap-allocated frame of the iterative post-order structural
/// approximator.
enum Step<'db> {
    Eval {
        ty: Type<'db>,
        dir: ApproxDirection,
    },
    StoreMemo {
        ty: Type<'db>,
        dir: ApproxDirection,
    },
    /// Leaves the capture whose bound was approximated last.
    LeaveCapture,
    /// Gives the approximated bound of a captured or anonymous type the
    /// nullability of that type.
    FinishBound {
        nullability: Nullability,
        dir: ApproxDirection,
    },
    EvalArg {
        arg: TypeArg<'db>,
        declared: Variance,
        dir: ApproxDirection,
    },
    FinishArg(ArgPosition<'db>),
    FinishApplied {
        orig: Type<'db>,
        base: TypeId<'db>,
        arg_count: usize,
        has_outer: bool,
    },
    FinishArray {
        orig: Type<'db>,
    },
    FinishFunction {
        orig: Type<'db>,
        has_receiver: bool,
        param_count: usize,
        suspend: bool,
    },
    FinishIntersection {
        orig: Type<'db>,
        count: usize,
    },
    FinishFlexible {
        orig: Type<'db>,
    },
}

/// Where a type argument stands, which says what its approximation makes of
/// the argument.
enum ArgPosition<'db> {
    /// A use-site `out` projection.
    Covariant,
    /// A use-site `in` projection in a type approximated in `dir`.
    Contravariant { dir: ApproxDirection },
    /// A bare argument of a parameter declared `out` or `in`.
    DeclaredVariance,
    /// A bare argument of an invariant parameter, to a subtype.
    InvariantSubtype,
    /// A bare captured argument `capture` of an invariant parameter whose
    /// lower bound was approximated, to a supertype.
    InvariantCapturedLower { capture: Type<'db> },
    /// A bare argument of an invariant parameter, to a supertype.
    InvariantSupertype { captured: bool },
}

/// The state of one approximation.
struct Approximator<'db> {
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    targets: ApproximationTargets,
    /// The captures whose bounds are being approximated, outermost first,
    /// each with the memo that holds outside it.
    active: Vec<(Type<'db>, Memo<'db>)>,
    memo: Memo<'db>,
    steps: Vec<Step<'db>>,
    types: Vec<Approximated<'db>>,
    /// Approximated arguments, `None` where no argument gives a subtype.
    args: Vec<(Option<TypeArg<'db>>, bool)>,
}

/// Approximates `root` to a supertype or subtype without captured types in
/// accordance with K2's `AbstractTypeApproximator`.
///
/// Uses an explicit heap-allocated post-order stack so deeply nested compound
/// types consume constant Rust stack space (`REQ-9889`) and each structural
/// node is visited once for each capture that is being unfolded around it.
fn approximate_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    root: Type<'db>,
    dir: ApproxDirection,
    targets: ApproximationTargets,
) -> Type<'db> {
    let mut walk = Approximator {
        db,
        view,
        targets,
        active: Vec::new(),
        memo: Memo::default(),
        steps: vec![Step::Eval { ty: root, dir }],
        types: Vec::new(),
        args: Vec::new(),
    };
    while let Some(step) = walk.steps.pop() {
        db.unwind_if_revision_cancelled();
        walk.advance(step);
    }
    walk.types.pop().map_or(root, |(ty, _)| ty)
}

impl<'db> Approximator<'db> {
    fn advance(&mut self, step: Step<'db>) {
        let db = self.db;
        match step {
            Step::Eval { ty, dir } => {
                if let Some(&known) = self.memo.get(&(ty, dir)) {
                    self.types.push(known);
                } else {
                    self.steps.push(Step::StoreMemo { ty, dir });
                    self.eval_type(ty, dir);
                }
            }
            Step::StoreMemo { ty, dir } => {
                self.memo
                    .extend(self.types.last().map(|&found| ((ty, dir), found)));
            }
            Step::LeaveCapture => {
                if let Some((_, outside)) = self.active.pop() {
                    self.memo = outside;
                }
            }
            Step::FinishBound { nullability, dir } => {
                if let Some((bound, _)) = self.types.pop() {
                    let bound = combine_nullability(db, self.view, nullability, bound, dir);
                    self.types.push((bound, true));
                }
            }
            Step::EvalArg { arg, declared, dir } => self.eval_type_arg(&arg, declared, dir),
            Step::FinishArg(position) => {
                if let Some(approximated) = self.types.pop() {
                    self.finish_arg(&position, approximated);
                }
            }
            Step::FinishApplied {
                orig,
                base,
                arg_count,
                has_outer,
            } => self.finish_applied(orig, base, arg_count, has_outer),
            Step::FinishArray { orig } => self.finish_compound(orig, 1, |elem| {
                Type::new(db, TypeKind::Array(elem[0]), orig.nullability(db))
            }),
            Step::FinishFunction {
                orig,
                has_receiver,
                param_count,
                suspend,
            } => {
                let first_param = usize::from(has_receiver);
                let ret = first_param + param_count;
                self.finish_compound(orig, ret + 1, |parts| {
                    Type::new(
                        db,
                        TypeKind::Function {
                            receiver: has_receiver.then(|| parts[0]),
                            params: parts[first_param..ret].into(),
                            ret: parts[ret],
                            suspend,
                        },
                        orig.nullability(db),
                    )
                });
            }
            Step::FinishIntersection { orig, count } => {
                let view = self.view;
                self.finish_compound(orig, count, |parts| intersect(db, view, orig, parts));
            }
            Step::FinishFlexible { orig } => self.finish_compound(orig, 2, |bounds| {
                Type::new(
                    db,
                    TypeKind::Flexible {
                        lower: bounds[0],
                        upper: bounds[1],
                    },
                    orig.nullability(db),
                )
            }),
        }
    }

    /// Replaces the last `count` types with `orig` where none of them changed,
    /// and with what `build` makes of them otherwise.
    fn finish_compound(
        &mut self,
        orig: Type<'db>,
        count: usize,
        build: impl FnOnce(Vec<Type<'db>>) -> Type<'db>,
    ) {
        let start = self.types.len().saturating_sub(count);
        let (parts, touched): (Vec<_>, Vec<_>) = self.types.drain(start..).unzip();
        let changed = touched.contains(&true);
        let ty = if changed { build(parts) } else { orig };
        self.types.push((ty, changed));
    }

    fn finish_arg(&mut self, position: &ArgPosition<'db>, (next, touched): Approximated<'db>) {
        let db = self.db;
        let arg = match *position {
            ArgPosition::Covariant => Some(TypeArg::Covariant(next)),
            ArgPosition::Contravariant { dir } => {
                if touched && dir == ApproxDirection::ToSupertype && next.is_nothing(db) {
                    Some(TypeArg::Star)
                } else {
                    Some(TypeArg::Contravariant(next))
                }
            }
            ArgPosition::DeclaredVariance => Some(TypeArg::Invariant(next)),
            ArgPosition::InvariantSubtype => (!touched).then_some(TypeArg::Invariant(next)),
            ArgPosition::InvariantCapturedLower { capture } => {
                if next.is_nothing(db) {
                    let position = ArgPosition::InvariantSupertype { captured: true };
                    self.steps.push(Step::FinishArg(position));
                    self.steps.push(Step::Eval {
                        ty: capture,
                        dir: ApproxDirection::ToSupertype,
                    });
                    return;
                }
                Some(TypeArg::Contravariant(next))
            }
            ArgPosition::InvariantSupertype { captured } => Some(if !touched {
                TypeArg::Invariant(next)
            } else if captured && is_unbounded_top(db, next) {
                TypeArg::Star
            } else {
                TypeArg::Covariant(next)
            }),
        };
        self.args.push((arg, touched));
    }

    fn finish_applied(
        &mut self,
        orig: Type<'db>,
        base: TypeId<'db>,
        arg_count: usize,
        has_outer: bool,
    ) {
        let db = self.db;
        let outer = if has_outer { self.types.pop() } else { None };
        let start = self.args.len().saturating_sub(arg_count);
        let (args, touched): (Vec<_>, Vec<_>) = self.args.drain(start..).unzip();
        if !touched.contains(&true) && !outer.is_some_and(|(_, touched)| touched) {
            self.types.push((orig, false));
            return;
        }
        let outer = outer.map(|(ty, _)| ty);
        // No type below the enclosing type holds a member class of it.
        let empty_outer = outer.is_some_and(|ty| matches!(ty.kind(db), TypeKind::Never));
        let built = match args.into_iter().collect::<Option<Box<[_]>>>() {
            Some(args) if !empty_outer => Type::new(
                db,
                TypeKind::Applied { base, args, outer },
                orig.nullability(db),
            ),
            _ => nothing_with_nullability(db, orig.nullability(db)),
        };
        self.types.push((built, true));
    }
}
