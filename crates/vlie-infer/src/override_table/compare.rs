// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Compares two members' signatures and types.

use super::*;

/// Compares the types two members of one table name.
pub struct Comparer<'db> {
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    checker: SubtypeChecker<'db>,
}

impl<'db> Comparer<'db> {
    /// A comparer of the members of `class`'s table, read in `view`.
    pub fn new(db: &'db dyn Db, view: ClassViewKey<'db>, class: TypeId<'db>) -> Self {
        Self {
            db,
            view,
            class,
            checker: SubtypeChecker::new(db, view),
        }
    }

    /// `ty`, a type `other` names, with `other`'s own type variables renamed
    /// to `member`'s (JLS 8.4.4), preserving each occurrence's nullability.
    fn renamed(
        &self,
        member: &TableMember<'db>,
        other: &TableMember<'db>,
        ty: Type<'db>,
    ) -> Type<'db> {
        if other.type_parameters.is_empty() || member.method_owner == other.method_owner {
            return ty;
        }
        let (Some(member_owner), Some(other_owner)) = (member.method_owner, other.method_owner)
        else {
            return ty;
        };
        rename_owner_type_params(
            self.db,
            other_owner,
            member_owner,
            member.type_parameters.len(),
            ty,
            None,
        )
    }

    /// Whether the type parameters of the two members, which declare as many,
    /// have the same bounds, in any order.
    fn type_parameters_match(
        &self,
        checker: &mut SubtypeChecker<'db>,
        member: &TableMember<'db>,
        other: &TableMember<'db>,
    ) -> SignatureMatch {
        let java = member.is_java || other.is_java;
        // A type parameter without a bound has the bound `Any?`, or `Any!` in
        // Java, which `Any` equals too.
        let is_default = |bound: &Type<'db>| {
            bound.is_bare(self.db, WellKnownType::KotlinAny)
                && (java || bound.nullability(self.db) == Nullability::Nullable)
        };
        let written = |parameter: &TableTypeParameter<'db>| {
            let bounds: Option<Vec<Type<'db>>> = parameter.bounds.iter().copied().collect();
            bounds.map(|bounds| bounds.into_iter().filter(|b| !is_default(b)).collect())
        };
        let mut result = SignatureMatch::Same;
        for (own, above) in member.type_parameters.iter().zip(&other.type_parameters) {
            let (Some(own), Some(above)): (Option<Vec<_>>, Option<Vec<_>>) =
                (written(own), written(above))
            else {
                result = SignatureMatch::Unknown;
                continue;
            };
            let above: Vec<_> = above
                .into_iter()
                .map(|b| self.renamed(member, other, b))
                .collect();
            match self.bounds_match(checker, &own, &above, java) {
                SignatureMatch::Different => return SignatureMatch::Different,
                SignatureMatch::Unknown => result = SignatureMatch::Unknown,
                SignatureMatch::Same => {}
            }
        }
        result
    }

    /// Whether each of the bounds `own` is one of `above` and the reverse.
    fn bounds_match(
        &self,
        checker: &mut SubtypeChecker<'db>,
        own: &[Type<'db>],
        above: &[Type<'db>],
        java: bool,
    ) -> SignatureMatch {
        if own.len() != above.len() {
            return SignatureMatch::Different;
        }
        let mut result = SignatureMatch::Same;
        for (bounds, others) in [(own, above), (above, own)] {
            for &bound in bounds {
                let matches: Vec<_> = others
                    .iter()
                    .map(|&other| self.parameter_types(checker, bound, other, java))
                    .collect();
                if matches.contains(&SignatureMatch::Same) {
                    continue;
                }
                if !matches.contains(&SignatureMatch::Unknown) {
                    return SignatureMatch::Different;
                }
                result = SignatureMatch::Unknown;
            }
        }
        result
    }

    /// Whether `member` and `other` have one signature: name, kind,
    /// receivers and value parameter types.
    pub fn signatures(
        &mut self,
        member: &TableMember<'db>,
        other: &TableMember<'db>,
    ) -> SignatureMatch {
        if member.name != other.name
            || member.property != other.property
            || member.extension != other.extension
            || member.receivers.len() != other.receivers.len()
            || member.parameters.len() != other.parameters.len()
            || member.type_parameters.len() != other.type_parameters.len()
        {
            return SignatureMatch::Different;
        }
        let java = member.is_java || other.is_java;
        // A variable-arity marker is not part of a JVM method's
        // signature. Its table type describes the element, so compare
        // its array shape with the fixed parameter.
        if member.parameters.iter().zip(&other.parameters).any(|(a, b)| {
            if a.vararg == b.vararg {
                return false;
            }
            let (vararg, fixed) = if a.vararg { (a, b) } else { (b, a) };
            matches!(
                (vararg.erasure.as_deref(), fixed.erasure.as_deref().and_then(|e| e.strip_suffix("[]"))),
                (Some(element), Some(component)) if element != component
            )
        }) {
            return SignatureMatch::Different;
        }
        let pairs = member
            .receivers
            .iter()
            .copied()
            .zip(other.receivers.iter().copied())
            .chain(
                member
                    .parameters
                    .iter()
                    .zip(&other.parameters)
                    .map(|(a, b)| {
                        (
                            self.parameter_for_signature(a, b),
                            self.parameter_for_signature(b, a),
                        )
                    }),
            );
        // `Column<S>` is no `Column<EntityID<S>>`: the type variables of the
        // class and of the member stand for one type each.
        let rigid: FxHashSet<_> = std::iter::once(self.class)
            .chain(member.method_owner)
            .collect();
        let mut checker = SubtypeChecker::with_distinct_rigid(self.db, self.view, rigid);
        let mut result = self.type_parameters_match(&mut checker, member, other);
        if result == SignatureMatch::Different {
            return result;
        }
        for (a, b) in pairs {
            let (Some(a), Some(b)) = (a, b) else {
                result = SignatureMatch::Unknown;
                continue;
            };
            let b = self.renamed(member, other, b);
            match self.parameter_types(&mut checker, a, b, java) {
                SignatureMatch::Different => return SignatureMatch::Different,
                SignatureMatch::Unknown => result = SignatureMatch::Unknown,
                SignatureMatch::Same => {}
            }
        }
        result
    }

    /// The full type of a vararg parameter when compared with a fixed one.
    /// The declared element erasure distinguishes a Java primitive array
    /// from a reference array of wrappers after Kotlin maps both elements
    /// to the same classifier.
    fn parameter_for_signature(
        &self,
        parameter: &TableParameter<'db>,
        other: &TableParameter<'db>,
    ) -> Option<Type<'db>> {
        let element = parameter.ty?;
        if !parameter.vararg || other.vararg {
            return Some(element);
        }
        let db = self.db;
        if let Some(primitive) = crate::kotlin_view::primitive_of(db, element)
            && parameter.erasure.as_deref() != Some(format!("{primitive:?}").as_str())
        {
            let base = vlie_def::kotlin_builtin_type_id_in_view(db, self.view, "Array")?;
            return Some(Type::new(
                db,
                TypeKind::Applied {
                    base,
                    args: Box::new([TypeArg::Covariant(element)]),
                    outer: None,
                },
                Nullability::NotNull,
            ));
        }
        Some(crate::kotlin_view::vararg_parameter(db, self.view, element))
    }

    fn parameter_types(
        &self,
        checker: &mut SubtypeChecker<'db>,
        a: Type<'db>,
        b: Type<'db>,
        java: bool,
    ) -> SignatureMatch {
        let db = self.db;
        if a == b {
            return SignatureMatch::Same;
        }
        let platform = |ty: Type<'db>| ty.nullability(db) == Nullability::Unknown;
        if java || platform(a) || platform(b) {
            if self.definite_nullness_differs(a, b) {
                return SignatureMatch::Different;
            }
            let (a, b) = (
                a.with_nullability_stripped(db),
                b.with_nullability_stripped(db),
            );
            if a == b || checker.kotlin_override_parameter_matches(a, b) {
                return SignatureMatch::Same;
            }
        } else if a.nullability(db) != b.nullability(db) {
            return SignatureMatch::Different;
        } else if checker.is_subtype(a, b) && checker.is_subtype(b, a) {
            return SignatureMatch::Same;
        }
        if self.distinct(a, b) {
            SignatureMatch::Different
        } else {
            SignatureMatch::Unknown
        }
    }

    /// JVM signature enhancement can require a definitely non-null variable,
    /// also nested inside an argument of a Java function interface. Platform
    /// nullability comparison preserves that distinction even for a projected
    /// contravariant argument: an unconstrained Kotlin `V` can still hold null.
    /// A platform occurrence leaves the qualifier open.
    fn definite_nullness_differs(&self, a: Type<'db>, b: Type<'db>) -> bool {
        let db = self.db;
        match (a.kind(db), b.kind(db)) {
            (TypeKind::TypeParam { .. }, TypeKind::Intersection(parts))
            | (TypeKind::Intersection(parts), TypeKind::TypeParam { .. }) => {
                let ordinary = if matches!(a.kind(db), TypeKind::TypeParam { .. }) {
                    a
                } else {
                    b
                };
                matches!(parts.as_ref(), [variable, any] if any.is_bare(db, vlie_salsa::WellKnownType::KotlinAny)
                    && (self.distinct(ordinary, *variable)
                        || (ordinary.nullability(db) != Nullability::Unknown
                            && crate::kotlin_view::holds_null(db, self.view, ordinary))))
            }
            (TypeKind::Applied { args: a, .. }, TypeKind::Applied { args: b, .. }) => {
                a.len() == b.len() && a.iter().zip(b).any(|(a, b)| {
                    matches!((a.inner(), b.inner()), (Some(a), Some(b)) if self.definite_nullness_differs(a, b))
                })
            }
            (TypeKind::Array(a), TypeKind::Array(b)) => self.definite_nullness_differs(*a, *b),
            _ => false,
        }
    }

    /// Whether two resolved types certainly differ: in nullability, in a
    /// classifier or in one of their arguments. Types that differ only in a
    /// projection, and any pair the model can't relate, stay undecided.
    fn distinct(&self, a: Type<'db>, b: Type<'db>) -> bool {
        let db = self.db;
        let expand = |mut ty: Type<'db>| {
            while let TypeKind::Alias { expansion, .. } = ty.kind(db) {
                ty = *expansion;
            }
            ty
        };
        let (a, b) = (expand(a), expand(b));
        let nullability = [a.nullability(db), b.nullability(db)];
        if !nullability.contains(&Nullability::Unknown) && nullability[0] != nullability[1] {
            return true;
        }
        match (a.kind(db), b.kind(db)) {
            (
                TypeKind::Applied {
                    base: a_base,
                    args: a_args,
                    ..
                },
                TypeKind::Applied {
                    base: b_base,
                    args: b_args,
                    ..
                },
            ) => {
                if a_base != b_base && self.erasures_differ(a, b) {
                    return true;
                }
                a_args.len() == b_args.len()
                    && a_args.iter().zip(b_args.iter()).any(|(a, b)| {
                        matches!((a.inner(), b.inner()), (Some(a), Some(b)) if self.distinct(a, b))
                    })
            }
            (TypeKind::Primitive(a), TypeKind::Primitive(b)) => a != b,
            (TypeKind::Array(a), TypeKind::Array(b)) => self.distinct(*a, *b),
            (
                TypeKind::Function {
                    receiver: a_receiver,
                    params: a_params,
                    ret: a_ret,
                    suspend: a_suspend,
                },
                TypeKind::Function {
                    receiver: b_receiver,
                    params: b_params,
                    ret: b_ret,
                    suspend: b_suspend,
                },
            ) => {
                a_suspend != b_suspend
                    || a_receiver.is_some() != b_receiver.is_some()
                    || a_params.len() != b_params.len()
                    || a_receiver
                        .iter()
                        .chain(a_params.iter())
                        .chain([a_ret])
                        .zip(b_receiver.iter().chain(b_params.iter()).chain([b_ret]))
                        .any(|(&a, &b)| self.distinct(a, b))
            }
            (
                TypeKind::TypeParam {
                    owner: a_owner,
                    index: a_index,
                },
                TypeKind::TypeParam {
                    owner: b_owner,
                    index: b_index,
                },
            ) => a_owner == b_owner && a_index != b_index,
            (TypeKind::TypeParam { .. }, TypeKind::Applied { .. } | TypeKind::Primitive(_))
            | (TypeKind::Applied { .. } | TypeKind::Primitive(_), TypeKind::TypeParam { .. }) => {
                true
            }
            _ => false,
        }
    }

    fn erasures_differ(&self, a: Type<'db>, b: Type<'db>) -> bool {
        let db = self.db;
        let erasure =
            |ty: Type<'db>| parameter_erasure_name(db, self.view, ty.with_nullability_stripped(db));
        matches!((erasure(a), erasure(b)), (Some(a), Some(b)) if a != b)
    }

    /// Whether the parameters of two members of one signature also have the
    /// same JVM erasures, which tells a Java `Integer` from a Kotlin `Int`
    /// when neither overrides the other.
    pub(super) fn same_erasures(a: &TableMember<'db>, b: &TableMember<'db>) -> bool {
        a.parameters.iter().zip(&b.parameters).all(|(a, b)| {
            if a.vararg == b.vararg {
                a.erasure == b.erasure
            } else {
                let (vararg, fixed) = if a.vararg { (a, b) } else { (b, a) };
                fixed.erasure.as_deref().and_then(|e| e.strip_suffix("[]"))
                    == vararg.erasure.as_deref()
            }
        })
    }

    /// Whether `member`'s return or property type is a subtype of the one
    /// `overridden` declares, `true` when either is unknown.
    pub fn conforms(&mut self, member: &TableMember<'db>, overridden: &TableMember<'db>) -> bool {
        let (Some(own), Some(above)) = (member.ty, overridden.ty) else {
            return true;
        };
        let above = self.renamed(member, overridden, above);
        if own == above || self.checker.is_subtype(own, above) {
            return true;
        }
        (overridden.is_java && self.conforms_to_mapped(own, above))
            || self.comparison_is_uncertain(own, above)
    }

    /// A failed subtype comparison is undecided if one of the class
    /// hierarchies, including those of substituted arguments, is incomplete.
    fn comparison_is_uncertain(&self, own: Type<'db>, above: Type<'db>) -> bool {
        [own, above]
            .into_iter()
            .any(|ty| !crate::supertypes::comparison_hierarchy_resolved(self.db, self.view, ty))
    }

    /// Whether `own` is a subtype of `above`, a Java collection type, which
    /// Kotlin reads as its read-only or mutable interface.
    fn conforms_to_mapped(&mut self, own: Type<'db>, above: Type<'db>) -> bool {
        let db = self.db;
        if !self.is_mapped_collection(above) {
            return false;
        }
        let supertypes = crate::supertypes::parameterized_supertypes(db, self.view, own);
        std::iter::once(own)
            .chain(supertypes.iter().copied())
            .any(|sup| !self.erasures_differ(sup, above) && self.arguments_conform(sup, above))
    }

    /// Whether each argument of `own` fits the same argument of `above`,
    /// whose own platform nullability accepts either.
    fn arguments_conform(&mut self, own: Type<'db>, above: Type<'db>) -> bool {
        let db = self.db;
        let (TypeKind::Applied { args: own, .. }, TypeKind::Applied { args: above, .. }) =
            (own.kind(db), above.kind(db))
        else {
            return false;
        };
        // A raw Java type states no arguments.
        above.is_empty()
            || own.len() == above.len()
                && own.iter().zip(above.iter()).all(|(own, above)| {
                    let Some(bound) = above.inner() else {
                        return true;
                    };
                    let Some(own) = own.inner() else {
                        return false;
                    };
                    let bound = bound.with_nullability_stripped(db);
                    if matches!(above, TypeArg::Contravariant(_)) {
                        self.checker.is_subtype(bound, own)
                    } else {
                        self.checker.is_subtype(own, bound) || self.conforms_to_mapped(own, bound)
                    }
                })
    }

    fn is_mapped_collection(&self, ty: Type<'db>) -> bool {
        matches!(ty.kind(self.db), TypeKind::Applied { base, .. }
            if matches!(base.fqn_ref(self.db).package.as_str(), "java.util" | "java.lang")
                && vlie_def::kotlin_inherited_name(&base.fqn_ref(self.db).display()).is_some())
    }

    /// Whether `member`'s property type is exactly `overridden`'s, as a `var`
    /// requires, `true` when either is unknown.
    pub fn same_type(&mut self, member: &TableMember<'db>, overridden: &TableMember<'db>) -> bool {
        let (Some(own), Some(above)) = (member.ty, overridden.ty) else {
            return true;
        };
        let above = self.renamed(member, overridden, above);
        own == above
            || own.nullability(self.db) == above.nullability(self.db)
                && self.checker.is_subtype(own, above)
                && self.checker.is_subtype(above, own)
            || self.comparison_is_uncertain(own, above)
    }
}
