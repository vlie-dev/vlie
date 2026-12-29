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
    /// to `member`'s (JLS 8.4.4). A Java `T` stays a platform type.
    fn renamed(
        &self,
        member: &TableMember<'db>,
        other: &TableMember<'db>,
        ty: Type<'db>,
    ) -> Type<'db> {
        if other.type_parameters == 0 || member.method_owner == other.method_owner {
            return ty;
        }
        let (Some(member_owner), Some(other_owner)) = (member.method_owner, other.method_owner)
        else {
            return ty;
        };
        let names = type_variables(self.db, member_owner, usize::from(member.type_parameters));
        let ty = substitute_owner_type_params(self.db, other_owner, ty, &names, None);
        if other.is_java {
            ty.with_nullability_stripped(self.db)
        } else {
            ty
        }
    }

    /// Whether the type variables of the two members, which declare as many,
    /// have one bound each: Kotlin overrides a function only by one whose
    /// type parameters have the same bounds.
    fn type_variables_match(
        &self,
        checker: &mut SubtypeChecker<'db>,
        member: &TableMember<'db>,
        other: &TableMember<'db>,
    ) -> SignatureMatch {
        if member.method_owner == other.method_owner || member.is_java || other.is_java {
            return SignatureMatch::Same;
        }
        let bounds = |of: &TableMember<'db>, index| {
            crate::declared_bounds::declared_bounds_as_written(
                self.db,
                self.view,
                of.method_owner?,
                index,
            )
        };
        let default = |bound: &Type<'db>| {
            bound.is_bare(self.db, WellKnownType::KotlinAny)
                && bound.nullability(self.db) == Nullability::Nullable
        };
        let mut result = SignatureMatch::Same;
        for index in 0..member.type_parameters {
            let (Some(mut own), Some(mut above)) = (bounds(member, index), bounds(other, index))
            else {
                result = SignatureMatch::Unknown;
                continue;
            };
            own.retain(|bound| !default(bound));
            above.retain(|bound| !default(bound));
            if own.iter().chain(&above).any(|bound| bound.has_error(self.db)) {
                result = SignatureMatch::Unknown;
                continue;
            }
            if own.len() != above.len() {
                return SignatureMatch::Different;
            }
            for (own, above) in own.into_iter().zip(above) {
                let above = self.renamed(member, other, above);
                match self.parameter_types(checker, own, above, false) {
                    SignatureMatch::Different => return SignatureMatch::Different,
                    SignatureMatch::Unknown => result = SignatureMatch::Unknown,
                    SignatureMatch::Same => {}
                }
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
            || member.type_parameters != other.type_parameters
            || member
                .parameters
                .iter()
                .zip(&other.parameters)
                .any(|(a, b)| a.vararg != b.vararg)
        {
            return SignatureMatch::Different;
        }
        let java = member.is_java || other.is_java;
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
                    .map(|(a, b)| (a.ty, b.ty)),
            );
        // `Column<S>` is no `Column<EntityID<S>>`: the type variables of the
        // class and of the member stand for one type each.
        let rigid: FxHashSet<_> = std::iter::once(self.class).chain(member.method_owner).collect();
        let mut checker = SubtypeChecker::with_distinct_rigid(self.db, self.view, rigid);
        let mut result = self.type_variables_match(&mut checker, member, other);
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
        a.parameters
            .iter()
            .zip(&b.parameters)
            .all(|(a, b)| a.erasure == b.erasure)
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
        overridden.is_java && self.conforms_to_mapped(own, above)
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
    }
}
