// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Capture conversion of a type's own wildcards and projections (JLS 5.1.10
//! and K2's `captureFromArguments`).

use rustc_hash::FxHashSet;
use vlie_hir_queries::ExprId;
use vlie_salsa::{Db, TypeId, WellKnownType};
use vlie_type_hierarchy::declared_bounds::declared_bounds_as_written;
use vlie_type_hierarchy::kotlin_nullability::holds_null;
use vlie_type_model::{CaptureBounds, CaptureSite, Nullability, Type, TypeArg, TypeKind};
use vlie_type_relations::subtype_checker::glb::flatten_upper_bounds;

use super::type_parameters::rigid_type_param_owners;
use super::{object_type, owner_is_java};
use crate::context::InferenceContext;

/// How deep a declared bound is followed to put the captures in it.
const MAX_DEPTH: usize = 64;

/// Language rules for top-level projection/wildcard capture conversion.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CaptureMode {
    /// Java (JLS §5.1.10): platform nullability on the capture and its bounds,
    /// `java.lang.Object` as the default upper bound.
    Java,
    /// Kotlin (K2 `captureFromArguments`): preserves Kotlin nullability on
    /// bounds and uses `kotlin.Any?` as the default upper bound for Kotlin
    /// declarations.
    Kotlin,
}

impl CaptureMode {
    /// The nullability of a capture itself.
    fn capture_nullability(self) -> Nullability {
        match self {
            Self::Java => Nullability::Unknown,
            Self::Kotlin => Nullability::NotNull,
        }
    }

    /// `bound` as a capture has it. A Java capture's bounds are types, and a
    /// nullness annotation is no part of a Java type (JLS 4.11), so `? super
    /// @NonNull T` admits a `T` however its declaration annotates it. Kotlin
    /// preserves nullability.
    fn bound<'db>(self, db: &'db dyn Db, bound: Type<'db>) -> Type<'db> {
        match self {
            Self::Java => bound.with_nullability_stripped(db),
            Self::Kotlin => bound,
        }
    }
}

/// Which bound of a wildcard capture is narrower.
enum Narrower {
    /// The bound the wildcard is written with.
    Written,
    /// The bound the parameter declares.
    Declared,
}

/// JLS 5.1.10 capture conversion of a Java type's own top-level wildcard
/// arguments: `? extends B` becomes a captured variable bounded above by `B`
/// met with the parameter's declared bound, `? super B` one bounded below by
/// `B` and above by the declared bound, and `?` one bounded by the declared
/// bound alone. A receiver is captured before its members are looked up, and
/// an argument before it constrains a call's inference variables (JLS
/// 15.12.2.2, 18.5.1). Each capture is fresh, so `site` tells this one from
/// any other capture in the same invocation (ADR-0541).
pub fn capture_java_type<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    site: CaptureSite,
) -> Type<'db> {
    capture_type(ctx, receiver, site, CaptureMode::Java)
}

/// K2 top-level projection capture conversion for a Kotlin argument or
/// extension receiver carrying `*`, `out`, or `in` projections: captures each
/// non-error, non-variable projection into a fresh [`TypeKind::Captured`] with
/// Kotlin nullability and `kotlin.Any?` default upper bounds so the constraint
/// solver can relate and approximate it accurately.
pub fn capture_kotlin_type<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    site: CaptureSite,
) -> Type<'db> {
    capture_type(ctx, ty, site, CaptureMode::Kotlin)
}

/// The capture of `ty`, the type of the Java expression `id`, identified by
/// that expression (ADR-0610).
pub fn capture_at_expression<'db>(
    ctx: &InferenceContext<'db>,
    id: ExprId<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    capture_java_type(ctx, ty, CaptureSite::Expression(id.into_raw().into_u32()))
}

fn capture_type<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    site: CaptureSite,
    mode: CaptureMode,
) -> Type<'db> {
    let TypeKind::Applied { base, args, outer } = receiver.kind(ctx.db) else {
        return receiver;
    };
    let should_capture = |arg: &TypeArg<'db>| match arg {
        TypeArg::Invariant(_) => false,
        TypeArg::Star => true,
        TypeArg::Covariant(t) | TypeArg::Contravariant(t) => {
            mode == CaptureMode::Java
                || (!vlie_inference_constraints::contains_unresolved_type(ctx.db, *t)
                    && !t.has_infer_var(ctx.db))
        }
    };
    if !args.iter().any(should_capture) {
        return receiver;
    }
    let indexed = || (0..=u16::MAX).zip(args.iter());
    // JLS 5.1.10 / K2 puts all fresh captures simultaneously into every
    // declared bound: `DatabaseProvider<?, ?, ?>` for `<G extends
    // GlobalState<O, ?, C>, O extends ..., C extends ...>` captures `G` below
    // `GlobalState<CAP_O, ?, CAP_C>` even though `O` and `C` are declared
    // after `G`. So each bound is read with a placeholder for every captured
    // projection, which `Type::capture_group` resolves to the captures,
    // however the parameters bound each other.
    let mut captured: Vec<TypeArg<'db>> = indexed()
        .map(|(index, arg)| {
            if should_capture(arg) {
                TypeArg::Invariant(Type::capture_self_placeholder(ctx.db, *base, index))
            } else {
                arg.clone()
            }
        })
        .collect();
    let declared: Vec<CaptureBounds<'db>> = indexed()
        .filter(|(_, arg)| should_capture(arg))
        .map(|(index, arg)| CaptureBounds {
            index,
            upper: mode.bound(
                ctx.db,
                star_capture_bound_in_mode(ctx, *base, index, &captured, mode),
            ),
            lower: match arg {
                TypeArg::Contravariant(t) => Some(mode.bound(ctx.db, *t)),
                _ => None,
            },
        })
        .collect();
    // A capture whose bounds are one type is that type, as javac's
    // `Types.capture` makes it: `List<? super Object>` captures to
    // `List<Object>`, which a `List<Object>` takes. javac decides it for one
    // parameter after another, so it reaches the bounds of the parameters
    // declared later, and one declared earlier is bounded by the capture.
    let mut bounds = meet_wildcard_bounds(ctx, *base, args, site, declared, mode);
    let mut exact: Vec<CaptureBounds<'db>> = Vec::new();
    for b in &mut bounds {
        let exact_at = |i: u16| exact.iter().find(|e| e.index == i).map(|e| e.upper);
        b.upper = b
            .upper
            .replace_capture_placeholders(ctx.db, *base, &exact_at);
        if b.lower == Some(b.upper) {
            exact.push(*b);
        }
    }
    let captures = Type::capture_group(ctx.db, *base, site, &bounds, mode.capture_nullability());
    for (b, capture) in bounds.iter().zip(captures) {
        let is_exact = b.lower == Some(b.upper);
        captured[usize::from(b.index)] =
            TypeArg::Invariant(if is_exact { b.upper } else { capture });
    }
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base: *base,
            args: captured.into(),
            outer: *outer,
        },
        receiver.nullability(ctx.db),
    )
}

/// The declared bounds `declared` of the captures of `args`, with the bound
/// of each `? extends` / `out` projection met (JLS 5.1.10 / K2).
fn meet_wildcard_bounds<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    args: &[TypeArg<'db>],
    site: CaptureSite,
    declared: Vec<CaptureBounds<'db>>,
    mode: CaptureMode,
) -> Vec<CaptureBounds<'db>> {
    let written = |b: &CaptureBounds<'db>| match &args[usize::from(b.index)] {
        TypeArg::Covariant(t) => Some(mode.bound(ctx.db, *t)),
        _ => None,
    };
    if !declared.iter().any(|b| written(b).is_some()) {
        return declared;
    }
    let both = |bound: Type<'db>, declared: Type<'db>| {
        let nullability = match mode {
            CaptureMode::Java => Nullability::Unknown,
            CaptureMode::Kotlin
                if holds_null(ctx.db, ctx.view, bound)
                    && holds_null(ctx.db, ctx.view, declared) =>
            {
                Nullability::Nullable
            }
            CaptureMode::Kotlin => Nullability::NotNull,
        };
        Type::new(
            ctx.db,
            TypeKind::Intersection(flatten_upper_bounds(ctx.db, &[bound, declared]).into()),
            nullability,
        )
    };
    let unmet: Vec<CaptureBounds<'db>> = declared
        .iter()
        .map(|b| CaptureBounds {
            upper: written(b).map_or(b.upper, |bound| both(bound, b.upper)),
            ..*b
        })
        .collect();
    let captures = Type::capture_group(ctx.db, owner, site, &unmet, mode.capture_nullability());
    declared
        .iter()
        .map(|b| {
            let Some(bound) = written(b) else {
                return *b;
            };
            let others = |i: u16| {
                let at = unmet.iter().position(|b| b.index == i)?;
                (i != b.index).then(|| captures[at])
            };
            let known = b.upper.replace_capture_placeholders(ctx.db, owner, &others);
            let upper = match narrower_bound(ctx, owner, bound, known, mode) {
                Some(Narrower::Written) => bound,
                Some(Narrower::Declared) => b.upper,
                None => both(bound, b.upper),
            };
            CaptureBounds { upper, ..*b }
        })
        .collect()
}

/// Decide which bound of a wildcard capture is narrower.
fn narrower_bound<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    bound: Type<'db>,
    declared: Type<'db>,
    mode: CaptureMode,
) -> Option<Narrower> {
    let declared_is_top = declared.is_bare(ctx.db, WellKnownType::JavaLangObject)
        || (declared.is_bare(ctx.db, WellKnownType::KotlinAny)
            && declared.nullability(ctx.db) == Nullability::Nullable);
    if declared_is_top || matches!(bound.kind(ctx.db), TypeKind::Error) {
        return Some(Narrower::Written);
    }
    let owners = rigid_type_param_owners(ctx);
    let rigid = if owners.contains(&owner) {
        owners.clone()
    } else {
        let mut with_owner = FxHashSet::clone(owners);
        with_owner.insert(owner);
        std::sync::Arc::new(with_owner)
    };
    let mut checker = vlie_type_relations::SubtypeChecker::with_rigid(ctx.db, ctx.view, rigid);
    let (cmp_bound, cmp_declared) = match mode {
        CaptureMode::Java => (
            bound.with_nullability_stripped(ctx.db),
            declared.with_nullability_stripped(ctx.db),
        ),
        CaptureMode::Kotlin => (bound, declared),
    };
    if checker.is_subtype(cmp_bound, cmp_declared) {
        Some(Narrower::Written)
    } else {
        checker
            .is_subtype(cmp_declared, cmp_bound)
            .then_some(Narrower::Declared)
    }
}

/// The upper bound the parameter `index` of `owner` gives the capture of its
/// argument, with the receiver's own arguments `args` in place of `owner`'s
/// parameters (JLS 5.1.10), so `CollAssert<?, Collection<? extends E>, E>`'s
/// `SELF` reaches a `CollAssert<?, Collection<? extends E>, E>` whose
/// `ELEMENT` is `E`. A bound written raw stays raw, so the capture of `?` for
/// `<T extends Collection>` converts to a `Collection<String>` unchecked
/// (spring's `Jaxb2CollectionHttpMessageConverter<?>`). Several bounds make
/// an intersection, and a bound that doesn't resolve bounds nothing.
pub fn star_capture_bound_in_mode<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    index: u16,
    args: &[TypeArg<'db>],
    mode: CaptureMode,
) -> Type<'db> {
    let receiver = ReceiverArguments {
        ctx,
        owner,
        args,
        mode,
    };
    let applied: Vec<Type<'db>> = declared_bounds_as_written(ctx.db, ctx.view, owner, index)
        .unwrap_or_default()
        .into_iter()
        .flat_map(|bound| match bound.kind(ctx.db) {
            TypeKind::Intersection(parts) => parts.to_vec(),
            _ => vec![bound],
        })
        .filter(|bound| !matches!(bound.kind(ctx.db), TypeKind::Error))
        .map(|bound| receiver.put_in(bound, 0))
        .collect();
    match applied[..] {
        [] => receiver.default_bound(),
        [bound] => bound,
        _ => {
            let nullability = match mode {
                CaptureMode::Kotlin
                    if applied
                        .iter()
                        .all(|bound| holds_null(ctx.db, ctx.view, *bound)) =>
                {
                    Nullability::Nullable
                }
                _ => Nullability::NotNull,
            };
            Type::new(
                ctx.db,
                TypeKind::Intersection(applied.into_boxed_slice()),
                nullability,
            )
        }
    }
}

/// The arguments a receiver gives the type parameters of its class `owner`.
struct ReceiverArguments<'a, 'db> {
    ctx: &'a InferenceContext<'db>,
    owner: TypeId<'db>,
    args: &'a [TypeArg<'db>],
    mode: CaptureMode,
}

impl<'db> ReceiverArguments<'_, 'db> {
    /// The bound of a parameter that declares none.
    fn default_bound(&self) -> Type<'db> {
        let top = object_type(self.ctx.db, self.ctx.view);
        match self.mode {
            CaptureMode::Kotlin if !owner_is_java(self.ctx, self.owner) => top.or_null(self.ctx.db),
            _ => top,
        }
    }

    /// The argument for `ty`, when `ty` is a type parameter of the class. One
    /// with no argument, which a raw receiver leaves, has `?`.
    fn argument_for(&self, ty: Type<'db>) -> Option<TypeArg<'db>> {
        match ty.kind(self.ctx.db) {
            TypeKind::TypeParam { owner, index } if *owner == self.owner => Some(
                self.args
                    .get(usize::from(*index))
                    .cloned()
                    .unwrap_or(TypeArg::Star),
            ),
            _ => None,
        }
    }

    /// `ty` with the argument in place of each type parameter of the class.
    /// Where `ty` itself is one, a wildcard gives its upper bound.
    fn put_in(&self, ty: Type<'db>, depth: usize) -> Type<'db> {
        let db = self.ctx.db;
        if depth >= MAX_DEPTH || !ty.has_type_param(db) {
            return ty;
        }
        if let Some(arg) = self.argument_for(ty) {
            return match arg {
                TypeArg::Invariant(t) | TypeArg::Covariant(t) => t,
                TypeArg::Contravariant(_) | TypeArg::Star => self.default_bound(),
            };
        }
        let inside = |part: Type<'db>| self.put_in(part, depth + 1);
        let kind = match ty.kind(db) {
            TypeKind::Applied { base, args, outer } => TypeKind::Applied {
                base: *base,
                args: args
                    .iter()
                    .map(|arg| self.put_in_argument(arg, depth + 1))
                    .collect(),
                outer: outer.map(inside),
            },
            other => other.map_parts(inside),
        };
        Type::new(db, kind, ty.nullability(db))
    }

    /// One type argument of a bound under [`Self::put_in`]. A wildcard
    /// argument takes the place of a parameter as itself, `? extends ?` being
    /// `?`.
    fn put_in_argument(&self, arg: &TypeArg<'db>, depth: usize) -> TypeArg<'db> {
        match arg {
            TypeArg::Invariant(t) => self
                .argument_for(*t)
                .unwrap_or_else(|| TypeArg::Invariant(self.put_in(*t, depth))),
            TypeArg::Covariant(t) => match self.argument_for(*t) {
                Some(TypeArg::Invariant(x) | TypeArg::Covariant(x)) => TypeArg::Covariant(x),
                Some(_) => TypeArg::Star,
                None => TypeArg::Covariant(self.put_in(*t, depth)),
            },
            TypeArg::Contravariant(t) => match self.argument_for(*t) {
                Some(TypeArg::Invariant(x) | TypeArg::Contravariant(x)) => {
                    TypeArg::Contravariant(x)
                }
                Some(_) => TypeArg::Star,
                None => TypeArg::Contravariant(self.put_in(*t, depth)),
            },
            TypeArg::Star => TypeArg::Star,
        }
    }
}
