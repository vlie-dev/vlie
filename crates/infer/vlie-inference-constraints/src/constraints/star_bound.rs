// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The upper bound a Kotlin star projection stands for.

use rustc_hash::FxHashSet;
use vlie_declaration_index::ClassViewKey;
use vlie_item_tree::Variance;
use vlie_salsa::{Db, TypeId, WellKnownType};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};
use vlie_type_relations::subtype_checker::SubtypeChecker;
use vlie_type_views::type_keys::collect_type_variable_owners;

use crate::InferenceSession;

/// How deep a declared bound's own structure is instantiated. What lies
/// deeper reads as unknown.
const MAX_BOUND_DEPTH: usize = 32;

/// Upper bound of a Kotlin star-projected type argument at `(owner, index)`:
/// the instantiated upper bound (or canonical minimal intersection when multiple
/// upper bounds are declared), substituting sibling type parameters of `owner`
/// from `owner_args` with a cycle guard, or `kotlin.Any?` when unbounded.
pub(super) fn star_projection_upper_bound<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    index: u16,
    owner_args: &[TypeArg<'db>],
) -> Type<'db> {
    let mut projection = StarProjection {
        db,
        view,
        owner,
        owner_args,
        visiting: FxHashSet::default(),
    };
    projection.upper_bound(index)
}

/// The type arguments `owner_args` of one parameterization of `owner`, as its
/// star-projected positions read the bounds `owner` declares.
struct StarProjection<'a, 'db> {
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    owner_args: &'a [TypeArg<'db>],
    /// The parameters whose bounds are being read, so parameters that bound
    /// each other end.
    visiting: FxHashSet<u16>,
}

impl<'db> StarProjection<'_, 'db> {
    fn upper_bound(&mut self, index: u16) -> Type<'db> {
        if !self.visiting.insert(index) {
            return self.any_nullable();
        }
        let bounds = self.instantiated_bounds(index);
        self.visiting.remove(&index);
        self.intersection(bounds)
            .unwrap_or_else(|| self.any_nullable())
    }

    /// The bounds `owner` declares for its `index`-th parameter, with
    /// `owner`'s type arguments in place of its parameters. A bound that
    /// doesn't resolve says nothing, and neither does the default one.
    fn instantiated_bounds(&mut self, index: u16) -> Vec<Type<'db>> {
        let db = self.db;
        let mut bounds = Vec::new();
        for bound in vlie_type_hierarchy::declared_bounds::type_parameter_upper_bounds(
            db, self.view, self.owner, index,
        ) {
            if crate::contains_unresolved_type(db, bound) {
                continue;
            }
            let instantiated = self.instantiate(bound, true, 0);
            match instantiated.kind(db) {
                TypeKind::Error => {}
                TypeKind::Intersection(parts) => bounds.extend(parts.iter().copied()),
                _ => bounds.push(instantiated),
            }
        }
        let is_default_top = |t: &Type<'db>| {
            (t.is_bare(db, WellKnownType::KotlinAny) && t.nullability(db) != Nullability::NotNull)
                || t.is_bare(db, WellKnownType::JavaLangObject)
        };
        if !bounds.iter().all(is_default_top) {
            bounds.retain(|t| !is_default_top(t));
        }
        bounds
    }

    /// The intersection of `bounds`, without each one that another lies
    /// below. `None` for no bound.
    fn intersection(&self, bounds: Vec<Type<'db>>) -> Option<Type<'db>> {
        let db = self.db;
        let mut owners = FxHashSet::default();
        for &bound in &bounds {
            collect_type_variable_owners(db, bound, &mut owners);
        }
        let mut checker = SubtypeChecker::with_distinct_rigid(db, self.view, owners);
        let mut minimal: Vec<Type<'db>> = Vec::new();
        for candidate in bounds {
            if minimal
                .iter()
                .any(|&kept| checker.is_subtype(kept, candidate))
            {
                continue;
            }
            minimal.retain(|&kept| !checker.is_subtype(candidate, kept));
            minimal.push(candidate);
        }
        if let [] | [_] = minimal.as_slice() {
            return minimal.pop();
        }
        // A value of every bound is null only where each of them has null.
        let has = |n: Nullability| minimal.iter().any(|t| t.nullability(db) == n);
        let nullability = if has(Nullability::NotNull) {
            Nullability::NotNull
        } else if has(Nullability::Nullable) {
            Nullability::Nullable
        } else {
            Nullability::Unknown
        };
        let parts = minimal.into_boxed_slice();
        Some(Type::new(db, TypeKind::Intersection(parts), nullability))
    }

    /// Substitute `owner`'s type parameters inside one of its bounds,
    /// preserving sibling projections (`*`, `out`, `in`) when they land in
    /// type arguments. `covariant` says whether `ty` stands where a supertype
    /// may replace it, rather than in a function type's input.
    fn instantiate(&mut self, ty: Type<'db>, covariant: bool, depth: usize) -> Type<'db> {
        let db = self.db;
        db.unwind_if_revision_cancelled();
        if !ty.mentions_type_param_of(db, self.owner) {
            return ty;
        }
        if depth >= MAX_BOUND_DEPTH {
            return Type::new_error(db);
        }
        let kind = match ty.kind(db) {
            TypeKind::TypeParam { owner, index } if *owner == self.owner => {
                let argument = self.argument_at(*index, covariant);
                return InferenceSession::occurrence(db, ty, argument);
            }
            TypeKind::Applied { base, args, outer } => self
                .instantiate_class(*base, args, *outer, covariant, depth)
                .unwrap_or(TypeKind::Never),
            TypeKind::Function {
                receiver,
                params,
                ret,
                suspend,
            } => TypeKind::Function {
                receiver: receiver.map(|r| self.instantiate(r, !covariant, depth + 1)),
                params: params
                    .iter()
                    .map(|p| self.instantiate(*p, !covariant, depth + 1))
                    .collect(),
                ret: self.instantiate(*ret, covariant, depth + 1),
                suspend: *suspend,
            },
            kind => kind.map_parts(|part| self.instantiate(part, covariant, depth + 1)),
        };
        Type::new(db, kind, ty.nullability(db))
    }

    /// The class type `base<args>` of the enclosing type `outer`, its type
    /// arguments instantiated. `None` where only a subtype may replace it and
    /// it has none but `Nothing`.
    fn instantiate_class(
        &mut self,
        base: TypeId<'db>,
        args: &[TypeArg<'db>],
        outer: Option<Type<'db>>,
        covariant: bool,
        depth: usize,
    ) -> Option<TypeKind<'db>> {
        let declared = vlie_hir_queries::class_type_params(self.db, self.view, base);
        let args = args
            .iter()
            .enumerate()
            .map(|(i, arg)| {
                let variance = declared.get(i).map_or(Variance::Invariant, |p| p.variance);
                self.instantiate_argument(arg, variance, covariant, depth + 1)
            })
            .collect::<Option<_>>()?;
        let outer = match outer {
            Some(outer) => {
                let outer = self.instantiate(outer, covariant, depth + 1);
                if matches!(outer.kind(self.db), TypeKind::Never) {
                    return None;
                }
                Some(outer)
            }
            None => None,
        };
        Some(TypeKind::Applied { base, args, outer })
    }

    /// What `owner`'s `index`-th type argument gives outside a type argument:
    /// the most a value of it can be where `covariant`, and the least it can
    /// be elsewhere.
    fn argument_at(&mut self, index: u16, covariant: bool) -> Type<'db> {
        let owner_args = self.owner_args;
        match (owner_args.get(usize::from(index)), covariant) {
            (Some(TypeArg::Invariant(t)), _)
            | (Some(TypeArg::Covariant(t)), true)
            | (Some(TypeArg::Contravariant(t)), false) => *t,
            (Some(TypeArg::Star), true) => self.upper_bound(index),
            (Some(TypeArg::Contravariant(_)) | None, true) => self.any_nullable(),
            (Some(TypeArg::Covariant(_) | TypeArg::Star) | None, false) => {
                Type::new_never(self.db, Nullability::NotNull)
            }
        }
    }

    /// Instantiate one type argument inside a bound, at a parameter declared
    /// with `variance`. An argument that is a parameter of `owner` takes the
    /// projection (`*`, `out`, `in`) of that parameter's own argument rather
    /// than stripping it into an invariant one, and is a star where the two
    /// projections exclude each other.
    ///
    /// Any other argument that names a projected parameter reads as the most
    /// it can be, so an invariant one becomes an `out` projection: `Cell<T>`
    /// with `T` below `Cat` makes `Cell<Cell<T>>` a
    /// `Cell<out Cell<out Cat>>`, which takes no `Cell<out Cat>`. It is `None`
    /// where only a subtype may replace the class type, which has none then.
    fn instantiate_argument(
        &mut self,
        arg: &TypeArg<'db>,
        variance: Variance,
        covariant: bool,
        depth: usize,
    ) -> Option<TypeArg<'db>> {
        let (ty, projected, takes_out, takes_in): (_, fn(Type<'db>) -> TypeArg<'db>, _, _) =
            match arg {
                TypeArg::Star => return Some(TypeArg::Star),
                TypeArg::Invariant(ty) => (
                    *ty,
                    TypeArg::Invariant,
                    variance != Variance::Contravariant,
                    variance != Variance::Covariant,
                ),
                TypeArg::Covariant(ty) => (*ty, TypeArg::Covariant, true, false),
                TypeArg::Contravariant(ty) => (*ty, TypeArg::Contravariant, false, true),
            };
        if covariant
            && let TypeKind::TypeParam { owner, index } = ty.kind(self.db)
            && *owner == self.owner
        {
            return Some(self.projected_parameter(ty, *index, projected, takes_out, takes_in));
        }
        let approximated = takes_out && takes_in && self.names_projected_parameter(ty);
        if approximated && !covariant {
            return None;
        }
        let projected = if approximated {
            TypeArg::Covariant
        } else {
            projected
        };
        Some(projected(self.instantiate(
            ty,
            covariant == takes_out,
            depth,
        )))
    }

    /// The type argument `occurrence`, `owner`'s `index`-th parameter, as the
    /// type argument of that parameter: `projected` where that is a type, and
    /// its projection where the position takes one.
    fn projected_parameter(
        &mut self,
        occurrence: Type<'db>,
        index: u16,
        projected: fn(Type<'db>) -> TypeArg<'db>,
        takes_out: bool,
        takes_in: bool,
    ) -> TypeArg<'db> {
        let (db, owner_args) = (self.db, self.owner_args);
        let (projection, ty): (fn(Type<'db>) -> TypeArg<'db>, _) =
            match owner_args.get(usize::from(index)) {
                Some(TypeArg::Invariant(t)) => (projected, *t),
                Some(TypeArg::Covariant(t)) if takes_out => (TypeArg::Covariant, *t),
                Some(TypeArg::Contravariant(t)) if takes_in => (TypeArg::Contravariant, *t),
                Some(TypeArg::Star) if takes_out => (TypeArg::Covariant, self.upper_bound(index)),
                _ => return TypeArg::Star,
            };
        projection(InferenceSession::occurrence(db, occurrence, ty))
    }

    /// Whether `ty` names a parameter of `owner` whose argument isn't one
    /// known type.
    fn names_projected_parameter(&self, ty: Type<'db>) -> bool {
        ty.mentions_type_param_where(self.db, &|owner, index| {
            owner == self.owner
                && !matches!(
                    self.owner_args.get(usize::from(index)),
                    Some(TypeArg::Invariant(_))
                )
        })
    }

    fn any_nullable(&self) -> Type<'db> {
        vlie_type_views::kotlin_view::builtin(self.db, self.view, "Any").or_null(self.db)
    }
}
